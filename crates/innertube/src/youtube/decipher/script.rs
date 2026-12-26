//! What the player script declares at its top level: the body of one function that wraps it all.
use std::collections::HashMap;

use oxc_ast::ast::{
    Argument, AssignmentTarget, BindingPattern, Class, Expression, Function, FunctionBody, IdentifierReference, Program, Statement,
    StaticMemberExpression,
};
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::{Scoping, SemanticBuilder};
use oxc_span::{GetSpan, Span};
use oxc_syntax::scope::{ScopeFlags, ScopeId};

use super::DecipherError;

/// Always there and never taken from the script, where it is the page's `this`.
const WINDOW: &str = "window";

#[derive(Clone, Copy)]
pub enum Value<'a> {
    Expression(&'a Expression<'a>),
    Function(&'a Function<'a>),
    Class(&'a Class<'a>),
}

impl<'a> Value<'a> {
    pub fn span(self) -> Span {
        match self {
            Self::Expression(it) => it.span(),
            Self::Function(it) => it.span,
            Self::Class(it) => it.span,
        }
    }

    pub fn as_function(self) -> Option<&'a Function<'a>> {
        match self {
            Self::Expression(Expression::FunctionExpression(it)) => Some(it),
            Self::Function(it) => Some(it),
            _ => None,
        }
    }
}

/// `name = value;`, where the name may be a path such as `g.Url`.
pub struct Declaration<'a> {
    pub name: String,
    pub value: Option<Value<'a>>,
    /// The object that a path is a member of; it has to exist first.
    owner: Option<&'a Expression<'a>>,
    /// The members of a prototype that got a short name: after `p = g.Url.prototype`, the `p = …` itself and every
    /// `p.member = …` that directly follows it.
    pub prototype: Vec<Declaration<'a>>,
}

pub struct Script<'a> {
    pub source: &'a str,
    /// The parameter of the wrapping function, an object that holds the script's shared names.
    pub parameter: &'a str,
    /// In the order of the script.
    pub declarations: Vec<Declaration<'a>>,
    index: HashMap<String, usize>,
    scoping: Scoping,
    scope: ScopeId,
}

impl<'a> Script<'a> {
    pub fn new(source: &'a str, program: &'a Program<'a>) -> Result<Self, DecipherError> {
        let (function, body) = wrapper(program).ok_or(DecipherError::Shape("wrapping function"))?;
        let parameter =
            function.params.items.first().and_then(|it| binding_name(&it.pattern)).ok_or(DecipherError::Shape("shared object"))?;
        // Also gives the function its scope id, so it comes first
        let scoping = SemanticBuilder::new().build(program).semantic.into_scoping();
        let mut script = Self {
            source,
            parameter,
            declarations: Vec::new(),
            index: HashMap::new(),
            scoping,
            scope: function.scope_id.get().ok_or(DecipherError::Shape("scope"))?,
        };
        script.collect(body);
        Ok(script)
    }

    pub fn get(&self, name: &str) -> Option<&Declaration<'a>> {
        self.index.get(name).map(|&at| &self.declarations[at])
    }

    pub fn text(&self, span: Span) -> &'a str {
        span.source_text(self.source)
    }

    fn collect(&mut self, body: &'a FunctionBody<'a>) {
        // The prototype alias in effect, and which declaration owns the prototype
        let mut alias: Option<(String, usize)> = None;
        for statement in &body.statements {
            match statement {
                Statement::VariableDeclaration(it) => {
                    alias = None;
                    for declarator in &it.declarations {
                        if let Some(name) = binding_name(&declarator.id) {
                            self.declare(name, declarator.init.as_ref().map(Value::Expression));
                        }
                    }
                }
                Statement::FunctionDeclaration(it) => {
                    if let Some(id) = &it.id {
                        self.declare(id.name.as_str(), Some(Value::Function(it)));
                    }
                }
                Statement::ClassDeclaration(it) => {
                    if let Some(id) = &it.id {
                        self.declare(id.name.as_str(), Some(Value::Class(it)));
                    }
                }
                Statement::ExpressionStatement(it) => {
                    let Expression::AssignmentExpression(it) = &it.expression else {
                        continue;
                    };
                    if !it.operator.is_assign() {
                        continue;
                    }
                    let (name, owner) = match &it.left {
                        AssignmentTarget::AssignmentTargetIdentifier(id) if self.is_own(id) => (id.name.to_string(), None),
                        AssignmentTarget::StaticMemberExpression(member) => match self.path(member) {
                            Some(path) => (path, Some(&member.object)),
                            None => continue,
                        },
                        _ => continue,
                    };
                    if let Some(owner) = self.prototype_owner(&it.right) {
                        alias = Some((name.clone(), owner));
                    }
                    let value = Some(Value::Expression(&it.right));
                    if let Some((prefix, at)) = &alias {
                        let rest = name.strip_prefix(prefix.as_str());
                        if rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.')) {
                            self.declarations[*at].prototype.push(Declaration { name: name.clone(), value, owner, prototype: Vec::new() });
                        } else {
                            alias = None;
                        }
                    }
                    if owner.is_none() {
                        self.declare(&name, value);
                    } else if !self.index.contains_key(&name) {
                        self.declare(&name, value);
                        if let Some(last) = self.declarations.last_mut() {
                            last.owner = owner;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// `var a;` comes before `a = …`, so a later value replaces an earlier one.
    fn declare(&mut self, name: &str, value: Option<Value<'a>>) {
        if let Some(&at) = self.index.get(name) {
            if value.is_some() {
                self.declarations[at].value = value;
            }
            return;
        }
        self.index.insert(name.to_owned(), self.declarations.len());
        self.declarations.push(Declaration { name: name.to_owned(), value, owner: None, prototype: Vec::new() });
    }

    /// The declaration that `x.prototype` belongs to.
    fn prototype_owner(&self, value: &Expression) -> Option<usize> {
        let Expression::StaticMemberExpression(member) = value else {
            return None;
        };
        if member.property.name != "prototype" {
            return None;
        }
        let name = match &member.object {
            Expression::Identifier(id) if self.is_own(id) => id.name.to_string(),
            Expression::StaticMemberExpression(object) => self.path(object)?,
            _ => return None,
        };
        self.index.get(&name).copied()
    }

    /// Whether the name is one of the script's own, rather than a local or a global one.
    pub fn is_own(&self, id: &IdentifierReference) -> bool {
        self.scope_of(id) == Some(self.scope)
    }

    pub fn is_global(&self, id: &IdentifierReference) -> bool {
        self.scope_of(id).is_none()
    }

    fn scope_of(&self, id: &IdentifierReference) -> Option<ScopeId> {
        let symbol = self.scoping.get_reference(id.reference_id.get()?).symbol_id()?;
        Some(self.scoping.symbol_scope_id(symbol))
    }

    /// `g.Url.prototype` as text, when it starts at one of the script's own names.
    fn path(&self, member: &StaticMemberExpression) -> Option<String> {
        let mut parts = vec![member.property.name.as_str()];
        let mut object = &member.object;
        loop {
            match object {
                Expression::StaticMemberExpression(it) => {
                    parts.push(it.property.name.as_str());
                    object = &it.object;
                }
                Expression::Identifier(id) if self.is_own(id) => {
                    parts.push(id.name.as_str());
                    break;
                }
                _ => return None,
            }
        }
        parts.reverse();
        Some(parts.join("."))
    }

    /// The names of the declarations that this one refers to, in the order they are written.
    pub fn dependencies(&self, declaration: &Declaration<'a>) -> Vec<String> {
        let mut visitor = Dependencies { script: self, names: Vec::new() };
        if let Some(owner) = declaration.owner {
            visitor.visit_expression(owner);
        }
        match declaration.value {
            // A placeholder takes its place, which refers to nothing
            Some(Value::Expression(it)) if !self.is_safe(it) => {}
            Some(Value::Expression(it)) => visitor.visit_expression(it),
            Some(Value::Function(it)) => visitor.visit_function(it, ScopeFlags::Function),
            Some(Value::Class(it)) => visitor.visit_class(it),
            None => {}
        }
        visitor.names
    }
}

struct Dependencies<'s, 'a> {
    script: &'s Script<'a>,
    names: Vec<String>,
}

impl<'a> Visit<'a> for Dependencies<'_, 'a> {
    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        let name = it.name.as_str();
        if name != self.script.parameter && name != WINDOW && self.script.is_own(it) {
            self.names.push(name.to_owned());
        }
    }

    fn visit_static_member_expression(&mut self, it: &StaticMemberExpression<'a>) {
        if let Some(path) = self.script.path(it)
            && self.script.index.contains_key(&path)
        {
            self.names.push(path);
        }
        walk::walk_static_member_expression(self, it);
    }
}

/// `(function (g) { … })(_yt_player)`
fn wrapper<'a>(program: &'a Program<'a>) -> Option<(&'a Function<'a>, &'a FunctionBody<'a>)> {
    program.body.iter().find_map(|statement| {
        let Statement::ExpressionStatement(it) = statement else {
            return None;
        };
        let Expression::CallExpression(call) = &it.expression else {
            return None;
        };
        let Expression::FunctionExpression(function) = &call.callee else {
            return None;
        };
        Some((&**function, function.body.as_deref()?))
    })
}

pub fn binding_name<'a>(pattern: &BindingPattern<'a>) -> Option<&'a str> {
    match pattern {
        BindingPattern::BindingIdentifier(id) => Some(id.name.as_str()),
        _ => None,
    }
}

pub fn is_string(argument: &Argument, wanted: &str) -> bool {
    matches!(argument, Argument::StringLiteral(it) if it.value == wanted)
}
