//! How the two things we need are recognised in the player script.
use oxc_ast::ast::{AssignmentTarget, Expression, Function, ObjectExpression, ObjectPropertyKind, PropertyKey, Statement};
use oxc_ast_visit::{Visit, walk};

use super::script::{binding_name, is_string};

/// The function that builds a signed address:
/// `function (url, name = "", value = "") { url = new g.Url(url, !0); url.set("alr", "yes"); … }`
pub fn builds_signed_url(function: &Function) -> bool {
    let [url, name, value, ..] = function.params.items.as_slice() else {
        return false;
    };
    let Some(url_name) = binding_name(&url.pattern).filter(|_| url.initializer.is_none()) else {
        return false;
    };
    if name.initializer.is_none() || value.initializer.is_none() {
        return false;
    }
    let mut constructs = false;
    let mut sets_alr = false;
    for statement in function.body.iter().flat_map(|body| &body.statements) {
        let Statement::ExpressionStatement(it) = statement else {
            continue;
        };
        match &it.expression {
            Expression::AssignmentExpression(it) if it.operator.is_assign() => {
                constructs |= matches!(
                    &it.left,
                    AssignmentTarget::AssignmentTargetIdentifier(id) if id.name == url_name
                ) && matches!(
                    &it.right,
                    Expression::NewExpression(new) if new.callee.is_member_expression()
                );
            }
            Expression::CallExpression(call) if call.callee.is_member_expression() => {
                sets_alr |= matches!(
                    call.arguments.as_slice(),
                    [key, value] if is_string(key, "alr") && is_string(value, "yes")
                );
            }
            _ => {}
        }
    }
    constructs && sets_alr
}

/// `{ signatureTimestamp: 20802 }` anywhere in the function: the API wants to know which script will sign.
pub fn signature_timestamp(function: &Function) -> Option<u32> {
    let mut finder = TimestampFinder(None);
    if let Some(body) = &function.body {
        finder.visit_function_body(body);
    }
    finder.0
}

struct TimestampFinder(Option<u32>);

impl<'a> Visit<'a> for TimestampFinder {
    fn visit_object_expression(&mut self, it: &ObjectExpression<'a>) {
        if self.0.is_some() {
            return;
        }
        self.0 = it.properties.iter().find_map(|property| {
            let ObjectPropertyKind::ObjectProperty(property) = property else {
                return None;
            };
            let PropertyKey::StaticIdentifier(key) = &property.key else {
                return None;
            };
            let Expression::NumericLiteral(value) = &property.value else {
                return None;
            };
            // A day count, far below the limits of u32
            (key.name == "signatureTimestamp").then_some(value.value as u32)
        });
        walk::walk_object_expression(self, it);
    }
}
