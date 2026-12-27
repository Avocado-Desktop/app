//! Real responses drift. A field of an unexpected shape becomes its default and is noted, so one odd item can't lose a page.
use std::cell::RefCell;

use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::Value;

const MAX_NOTES: usize = 100;

thread_local! { static PROBLEMS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) }; }

pub(crate) fn note(problem: String) {
    PROBLEMS.with_borrow_mut(|problems| {
        if problems.len() < MAX_NOTES {
            problems.push(problem);
        }
    });
}

/// What didn't fit since the last call, on this thread.
pub fn take_problems() -> Vec<String> {
    PROBLEMS.take()
}

pub(crate) fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(deserializer: D) -> Result<T, D::Error> {
    let value = Value::deserialize(deserializer)?;
    if value.is_null() {
        return Ok(T::default());
    }
    Ok(T::deserialize(&value).unwrap_or_else(|error| {
        note(format!("{}: {error}", std::any::type_name::<T>()));
        let Value::Array(items) = value else { return T::default() };
        // One odd item doesn't take the others with it
        let fine = items.into_iter().filter(|item| T::deserialize(Value::Array(vec![item.clone()])).is_ok());
        T::deserialize(Value::Array(fine.collect())).unwrap_or_default()
    }))
}

/// Structs of the format: camelCase, every field optional and lenient.
macro_rules! data {
    ($($(#[$meta:meta])* $name:ident { $($(#[$field_meta:meta])* $field:ident: $type:ty),* $(,)? })*) => {$(
        $(#[$meta])*
        #[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct $name {
            $($(#[$field_meta])* #[serde(deserialize_with = "crate::lenient::lenient")] pub $field: $type,)*
        }
    )*};
}
pub(crate) use data;
