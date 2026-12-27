//! Some commands in an answer are only the key of one, which comes at the end of the same answer.
use std::collections::HashMap;

use serde_json::{Map, Value};

/// Puts them where they are referred to.
pub fn fill_in(answer: &mut Value) {
    let mutations = answer.pointer("/frameworkUpdates/entityBatchUpdate/mutations").and_then(Value::as_array);
    let entities = mutations.into_iter().flatten().filter_map(|it| Some((plain(it["entityKey"].as_str()?), it.get("payload")?.clone())));
    let entities: HashMap<_, _> = entities.collect();
    walk(answer, &entities);
}
/// Keys are in Base64, whose padding is written in two ways.
fn plain(key: &str) -> String {
    key.replace("%3D", "=")
}
fn walk(node: &mut Value, entities: &HashMap<String, Value>) {
    match node {
        Value::Array(items) => items.iter_mut().for_each(|item| walk(item, entities)),
        Value::Object(fields) => {
            if let Some(Value::Object(command)) = fields.get_mut("executeEntityCommand") {
                refer(command, entities);
            }
            fields.values_mut().for_each(|value| walk(value, entities));
        }
        _ => {}
    }
}
fn refer(command: &mut Map<String, Value>, entities: &HashMap<String, Value>) {
    let Some(key) = command.get("commandEntityKey").and_then(Value::as_str).map(plain) else { return };
    // Should it not be there, then its name says so in the message that the window shows
    let (name, entity) = entities.get(&key).map_or(("withoutEntity", Value::Null), |entity| ("entity", entity.clone()));
    command.insert(name.into(), entity);
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::Endpoint;

    #[test]
    fn a_command_is_found_by_its_key() {
        let reload =
            json!({ "browseSectionListReloadEndpoint": { "continuation": { "reloadContinuationData": { "continuation": "t" } } } });
        let mut answer = json!({
            "options": [
                { "selectedCommand": { "executeEntityCommand": { "commandEntityKey": "a%3D" } } },
                { "selectedCommand": { "executeEntityCommand": { "commandEntityKey": "b" } } },
            ],
            "frameworkUpdates": { "entityBatchUpdate": { "mutations": [
                { "entityKey": "a=", "payload": { "commandEntity": { "key": "a=", "command": { "commandExecutorCommand": { "commands": [reload] } } } } },
            ] } },
        });
        fill_in(&mut answer);
        let read = |i: usize| serde_json::from_value::<Endpoint>(answer["options"][i]["selectedCommand"].clone()).unwrap();
        assert_eq!(read(0), Endpoint::ReloadSections("t".into()));
        assert_eq!(read(1), Endpoint::Unknown("executeEntityCommand (commandEntityKey, withoutEntity)".into()));
    }
}
