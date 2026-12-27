//! The driver of Safari.

mod safari;
#[cfg(test)]
mod tests;

use std::time::Duration;

use serde_json::Value;

#[derive(Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) session: Duration,
    pub(crate) command: Duration,
}

pub(crate) struct Classic;

impl Classic {
    pub(crate) async fn at(_address: &str, _limits: Limits) -> Result<Self, String> {
        todo!()
    }

    pub(crate) async fn eval(&self, _expression: &str) -> Result<Value, String> {
        todo!()
    }

    pub(crate) async fn goto(&self, _url: &str) -> Result<(), String> {
        todo!()
    }

    pub(crate) async fn reload(&self) -> Result<(), String> {
        todo!()
    }

    pub(crate) async fn is_drawn(&self) -> Result<bool, String> {
        todo!()
    }

    pub(crate) async fn click(&self, _point: &Value) -> Result<(), String> {
        todo!()
    }

    pub(crate) async fn press(&self, _key: &str) -> Result<(), String> {
        todo!()
    }

    pub(crate) async fn insert_text(&self, _text: &str) -> Result<(), String> {
        todo!()
    }
}
