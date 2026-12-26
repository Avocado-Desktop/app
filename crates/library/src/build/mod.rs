//! Small builders for the pieces that pages are made of.

pub mod atoms;
pub mod containers;
pub mod items;
pub mod menus;

use serde_json::Value;

pub trait With {
    /// Adds a field if it has a value. The format leaves absent fields out instead of sending null.
    fn with(self, field: &str, value: Option<Value>) -> Self;
}

impl With for Value {
    fn with(mut self, field: &str, value: Option<Value>) -> Self {
        if let (Some(object), Some(value)) = (self.as_object_mut(), value) {
            object.insert(field.into(), value);
        }
        self
    }
}
