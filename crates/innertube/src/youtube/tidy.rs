//! Some parts of an answer are only the key of what comes at the end of it, or are wrapped in something of no use here. After this
//! they are where the rest of the program looks for them.
use std::collections::HashMap;

use serde_json::{Map, Value};

pub fn tidy(answer: &mut Value) {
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
            // A song that also has a video, or the other way round. The site can switch between both.
            if let Some(song) = fields.get_mut("playlistPanelVideoWrapperRenderer").and_then(|both| both.get_mut("primaryRenderer")) {
                *node = song.take();
                return walk(node, entities);
            }
            if let Some(Value::Object(command)) = fields.get_mut("executeEntityCommand") {
                refer(command, entities);
            }
            if let Some(option) = fields.get_mut("musicMultiSelectMenuItemRenderer") {
                choose(option, entities);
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
/// An option that opens a page with a value from a form, such as the charts of a country: the page is told the value.
fn choose(option: &mut Value, entities: &HashMap<String, Value>) {
    let choice = option.get("formItemEntityKey").and_then(Value::as_str).and_then(|key| entities.get(&plain(key)));
    let Some(value) = choice.and_then(|choice| choice.pointer("/musicFormBooleanChoice/opaqueToken")).cloned() else { return };
    let commands = option.pointer_mut("/selectedCommand/commandExecutorCommand/commands").and_then(Value::as_array_mut);
    for command in commands.into_iter().flatten() {
        if let Some(page) = command.pointer_mut("/musicBrowseFormBinderCommand/browseEndpoint").and_then(Value::as_object_mut) {
            page.insert("formValue".into(), value.clone());
        }
    }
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
        tidy(&mut answer);
        let read = |i: usize| serde_json::from_value::<Endpoint>(answer["options"][i]["selectedCommand"].clone()).unwrap();
        assert_eq!(read(0), Endpoint::ReloadSections("t".into()));
        assert_eq!(read(1), Endpoint::Unknown("executeEntityCommand (commandEntityKey, withoutEntity)".into()));
    }

    #[test]
    fn a_song_is_taken_out_of_its_pair() {
        let song = |id: &str| json!({ "playlistPanelVideoRenderer": { "videoId": id } });
        let pair = json!({ "primaryRenderer": song("a"), "counterpart": [{ "counterpartRenderer": song("b") }] });
        let mut answer = json!({ "contents": [{ "playlistPanelVideoWrapperRenderer": pair }, song("c")] });
        tidy(&mut answer);
        assert_eq!(answer, json!({ "contents": [song("a"), song("c")] }));
    }

    #[test]
    fn a_country_is_told_to_the_page_it_opens() {
        let binder =
            json!({ "musicBrowseFormBinderCommand": { "browseEndpoint": { "browseId": "FEmusic_charts" }, "formEntityKey": "f" } });
        let checked = json!({ "musicCheckboxFormItemMutatedCommand": { "formItemEntityKey": "jp%3D", "newCheckedState": true } });
        let command = json!({ "commandExecutorCommand": { "commands": [checked, binder] } });
        let mut answer = json!({
            "option": { "musicMultiSelectMenuItemRenderer": { "formItemEntityKey": "jp%3D", "selectedCommand": command } },
            "frameworkUpdates": { "entityBatchUpdate": { "mutations": [
                { "entityKey": "jp%3D", "payload": { "musicFormBooleanChoice": { "selected": false, "opaqueToken": "JP" } } },
            ] } },
        });
        tidy(&mut answer);
        let read = answer.pointer("/option/musicMultiSelectMenuItemRenderer/selectedCommand").unwrap();
        let Endpoint::Browse(page) = serde_json::from_value(read.clone()).unwrap() else { panic!("{read}") };
        assert_eq!((page.browse_id.as_str(), page.form_value.as_deref()), ("FEmusic_charts", Some("JP")));
    }
}
