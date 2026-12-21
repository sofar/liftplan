// SPDX-License-Identifier: GPL-3.0-or-later
//! The option model shared by loom drivers and the config window.
//!
//! A driver declares an `options` array. Each entry is a setting with a type
//! that the user can change. The app shows a widget for each option and
//! collects the values. At connect time it hands them back to the driver as a
//! `settings` table. Transports add their own base options the same way. One
//! example is the serial `baud` option.

use std::collections::HashMap;

use mlua::Table;

/// The kind of a configurable option, which selects its editor widget.
#[derive(Debug, Clone)]
pub enum OptionType {
    Number { min: Option<f64>, max: Option<f64> },
    Text,
    Bool,
    Enum { choices: Vec<String> },
}

/// A concrete value for an option.
#[derive(Debug, Clone, PartialEq)]
pub enum OptionValue {
    Number(f64),
    Text(String),
    Bool(bool),
    Enum(String),
}

impl OptionValue {
    /// Read the value as an unsigned integer, if it is a number.
    pub fn as_u32(&self) -> Option<u32> {
        match self {
            OptionValue::Number(n) => Some(*n as u32),
            _ => None,
        }
    }

    /// Write the value into a Lua table under `key`. Whole numbers are written
    /// as Lua integers so drivers can use them with integer and bitwise
    /// operators.
    fn set_lua(&self, table: &Table, key: &str) -> mlua::Result<()> {
        match self {
            OptionValue::Number(n) if n.fract() == 0.0 => table.set(key, *n as i64),
            OptionValue::Number(n) => table.set(key, *n),
            OptionValue::Text(s) | OptionValue::Enum(s) => table.set(key, s.clone()),
            OptionValue::Bool(b) => table.set(key, *b),
        }
    }
}

/// The full specification of one configurable option.
#[derive(Debug, Clone)]
pub struct OptionSpec {
    pub key: String,
    pub label: String,
    pub ty: OptionType,
    pub default: OptionValue,
}

/// Parse a driver's `options` array into specs. The array is a Lua sequence of
/// `{key, label, type, ...}` tables. Broken entries are skipped.
pub fn parse_options(options: &Table) -> Vec<OptionSpec> {
    let mut specs = Vec::new();
    for item in options.sequence_values::<Table>() {
        let Ok(opt) = item else { continue };
        let key: String = opt.get("key").unwrap_or_default();
        if key.is_empty() {
            continue;
        }
        let label: String = opt.get("label").unwrap_or_else(|_| key.clone());
        let ty_name: String = opt
            .get::<String>("type")
            .unwrap_or_else(|_| "text".to_string());

        let (ty, default) = match ty_name.as_str() {
            "number" => {
                let min = opt.get::<f64>("min").ok();
                let max = opt.get::<f64>("max").ok();
                let d = opt.get::<f64>("default").unwrap_or(0.0);
                (OptionType::Number { min, max }, OptionValue::Number(d))
            }
            "bool" | "boolean" => {
                let d = opt.get::<bool>("default").unwrap_or(false);
                (OptionType::Bool, OptionValue::Bool(d))
            }
            "enum" | "choice" => {
                let choices: Vec<String> = opt
                    .get::<Table>("choices")
                    .map(|t| t.sequence_values::<String>().flatten().collect())
                    .unwrap_or_default();
                let d = opt
                    .get::<String>("default")
                    .ok()
                    .or_else(|| choices.first().cloned())
                    .unwrap_or_default();
                (OptionType::Enum { choices }, OptionValue::Enum(d))
            }
            _ => {
                let d = opt.get::<String>("default").unwrap_or_default();
                (OptionType::Text, OptionValue::Text(d))
            }
        };

        specs.push(OptionSpec {
            key,
            label,
            ty,
            default,
        });
    }
    specs
}

/// Build the default value map for a set of option specs.
pub fn defaults(specs: &[OptionSpec]) -> HashMap<String, OptionValue> {
    specs
        .iter()
        .map(|s| (s.key.clone(), s.default.clone()))
        .collect()
}

/// Build a Lua `settings` table from resolved option values.
pub fn to_lua_table(lua: &mlua::Lua, values: &HashMap<String, OptionValue>) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    for (key, value) in values {
        value.set_lua(&table, key)?;
    }
    Ok(table)
}
