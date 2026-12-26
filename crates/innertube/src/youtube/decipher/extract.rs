//! Cuts the signing function and all that it needs out of the player script.
use std::collections::HashSet;
use std::fmt::Write;

use oxc_allocator::Allocator;
use oxc_ast::ast::Expression;
use oxc_parser::{ParseOptions, Parser};
use oxc_span::SourceType;
use serde::{Deserialize, Serialize};

use super::safety::placeholder;
use super::script::{Declaration, Script, Value};
use super::{DecipherError, matchers};

/// The part of a player script that signs addresses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reduced {
    pub signature_timestamp: u32,
    /// An expression whose value is the signing function.
    pub script: String,
}

/// Takes a while for the real script, a few megabytes long, so not for an async thread.
pub fn reduce(source: &str) -> Result<Reduced, DecipherError> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::script())
        .with_options(ParseOptions { preserve_parens: false, ..ParseOptions::default() })
        .parse();
    if parsed.fatal_error {
        let reason = parsed.diagnostics.first().map(ToString::to_string);
        return Err(DecipherError::Parse(reason.unwrap_or_default()));
    }
    let script = Script::new(source, &parsed.program)?;
    let functions = || {
        let all = script.declarations.iter();
        all.filter_map(|it| Some((it, it.value?.as_function()?)))
    };
    let (signer, _) =
        functions().find(|(_, function)| matchers::builds_signed_url(function)).ok_or(DecipherError::Shape("signing function"))?;
    let signature_timestamp =
        functions().find_map(|(_, function)| matchers::signature_timestamp(function)).ok_or(DecipherError::Shape("signature timestamp"))?;
    Ok(Reduced { signature_timestamp, script: emit(&script, signer) })
}

fn emit<'a>(script: &Script<'a>, signer: &Declaration<'a>) -> String {
    let order = closure(script, signer);
    let mut out = format!("(function({}) {{\n", script.parameter);
    out.push_str("var window = Object.create(null), document = {}, self = window;\n");
    // Functions may refer to each other in circles, so every name exists before any gets its value
    for name in order.iter().map(|it| &it.name) {
        if !name.contains('.') {
            let _ = writeln!(out, "var {name};");
        }
    }
    for declaration in &order {
        render(script, declaration, &mut out);
    }
    let _ = write!(out, "return {};\n}})({{}})", signer.name);
    out
}

/// Everything reachable from a declaration, each after what it refers to.
fn closure<'s, 'a>(script: &'s Script<'a>, root: &'s Declaration<'a>) -> Vec<&'s Declaration<'a>> {
    enum Step<'s, 'a> {
        Enter(&'s Declaration<'a>),
        Emit(&'s Declaration<'a>),
    }
    // Holds what is left to do, the next step last
    let mut steps = vec![Step::Enter(root)];
    let mut seen = HashSet::new();
    let mut order = Vec::new();
    while let Some(step) = steps.pop() {
        let declaration = match step {
            Step::Emit(declaration) => {
                order.push(declaration);
                continue;
            }
            Step::Enter(declaration) => declaration,
        };
        if !seen.insert(declaration.name.as_str()) {
            continue;
        }
        for member in declaration.prototype.iter().rev().chain([declaration]) {
            steps.push(Step::Emit(member));
            let names = script.dependencies(member);
            let needed = names.iter().rev().filter_map(|name| script.get(name));
            steps.extend(needed.map(Step::Enter));
        }
    }
    order
}

fn render(script: &Script, declaration: &Declaration, out: &mut String) {
    let Some(value) = declaration.value else {
        return;
    };
    let name = &declaration.name;
    let text = script.text(value.span());
    let _ = match value {
        Value::Expression(it) if !script.is_safe(it) => {
            writeln!(out, "{name} = {};", placeholder(it))
        }
        // Such as `document`, which may not exist here
        Value::Expression(Expression::Identifier(id)) if script.is_global(id) => {
            writeln!(out, "{name} = typeof {text} === 'undefined' ? undefined : {text};")
        }
        Value::Expression(it) if !it.is_function() && !it.is_literal() => {
            // One value that can't be made here shouldn't take the rest down with it
            writeln!(out, "try {{ {name} = {text}; }} catch {{}}")
        }
        _ => writeln!(out, "{name} = {text};"),
    };
}
