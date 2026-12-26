//! Which initial values can be evaluated without running anything else of the script.
use oxc_ast::ast::{Argument, ArrayExpressionElement, AssignmentTarget, Expression, ObjectMethodKind, ObjectPropertyKind};

use super::script::Script;

/// Language built-ins that have no effect when called.
const FUNCTIONS: &[&str] = &[
    "Array",
    "ArrayBuffer",
    "BigInt",
    "BigInt64Array",
    "BigUint64Array",
    "Boolean",
    "DataView",
    "Date",
    "Error",
    "Float32Array",
    "Float64Array",
    "Int16Array",
    "Int32Array",
    "Int8Array",
    "Map",
    "Number",
    "Object",
    "RegExp",
    "Set",
    "String",
    "Symbol",
    "Uint16Array",
    "Uint32Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "WeakMap",
    "WeakSet",
    "decodeURI",
    "decodeURIComponent",
    "encodeURI",
    "encodeURIComponent",
    "escape",
    "isFinite",
    "isNaN",
    "parseFloat",
    "parseInt",
    "unescape",
];
const METHODS: &[&str] = &["hasOwnProperty", "isPrototypeOf", "parse", "split", "stringify", "toString", "valueOf"];

impl<'a> Script<'a> {
    pub fn is_safe(&self, value: &Expression<'a>) -> bool {
        match value {
            Expression::ClassExpression(_)
            | Expression::FunctionExpression(_)
            | Expression::ArrowFunctionExpression(_)
            | Expression::Identifier(_) => true,
            Expression::TemplateLiteral(it) => it.expressions.iter().all(|it| self.is_safe(it)),
            Expression::ArrayExpression(it) => it.elements.iter().all(|element| match element {
                ArrayExpressionElement::Elision(_) => true,
                other => other.as_expression().is_some_and(|it| self.is_safe(it)),
            }),
            Expression::ObjectExpression(it) => it.properties.iter().all(|property| match property {
                ObjectPropertyKind::ObjectProperty(it) => !it.key.is_expression() && (it.value.is_function() || it.value.is_literal()),
                ObjectPropertyKind::MethodProperty(it) => !it.key.is_expression() && it.kind == ObjectMethodKind::Method,
                ObjectPropertyKind::SpreadProperty(_) => false,
            }),
            Expression::CallExpression(call) => match &call.callee {
                Expression::Identifier(id) => self.is_global(id) && FUNCTIONS.contains(&id.name.as_str()) && self.are_safe(&call.arguments),
                Expression::StaticMemberExpression(member) => {
                    METHODS.contains(&member.property.name.as_str()) && self.is_safe(&member.object) && self.are_safe(&call.arguments)
                }
                _ => false,
            },
            Expression::NewExpression(new) => {
                matches!(
                    &new.callee,
                    Expression::Identifier(id)
                        if self.is_global(id) && FUNCTIONS.contains(&id.name.as_str())
                ) && self.are_safe(&new.arguments)
            }
            Expression::UnaryExpression(it) => self.is_safe(&it.argument),
            Expression::StaticMemberExpression(it) => it.property.name == "prototype",
            Expression::LogicalExpression(it) => self.is_safe(&it.left) && self.is_safe(&it.right),
            Expression::BinaryExpression(it) => self.is_safe(&it.left) && self.is_safe(&it.right),
            Expression::AssignmentExpression(it) => {
                let target = match &it.left {
                    AssignmentTarget::AssignmentTargetIdentifier(id) => self.is_own(id),
                    AssignmentTarget::StaticMemberExpression(member) => {
                        matches!(&member.object, Expression::Identifier(id) if self.is_own(id))
                    }
                    _ => false,
                };
                target && self.is_safe(&it.right)
            }
            other => other.is_literal(),
        }
    }

    fn are_safe(&self, arguments: &[Argument<'a>]) -> bool {
        arguments.iter().all(|it| it.as_expression().is_some_and(|it| self.is_safe(it)))
    }
}

/// Stands in for a value that isn't safe, of the same kind where that shows.
pub fn placeholder(value: &Expression) -> &'static str {
    match value {
        Expression::ObjectExpression(_)
        | Expression::NewExpression(_)
        | Expression::StaticMemberExpression(_)
        | Expression::ComputedMemberExpression(_)
        | Expression::LogicalExpression(_) => "{}",
        Expression::ArrayExpression(_) => "[]",
        _ => "undefined",
    }
}
