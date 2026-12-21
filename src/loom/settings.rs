// SPDX-License-Identifier: GPL-3.0-or-later
//! Saved loom settings. This is the selected driver and, for each driver, the
//! connection target and option values (baud, shaft count, ...).
//!
//! They are stored as a small tab-separated text file in the app's config
//! folder. That way the app needs no serialization library. The format is:
//!
//! ```text
//! driver  <name>
//! target  <driver>  <device>  <host>  <port>
//! option  <driver>  <key>  number|text|bool|enum  <value>
//! ```
//!
//! Unknown or broken lines are skipped. An old or hand-edited file never stops
//! the app from starting.

use std::collections::HashMap;
use std::path::PathBuf;

use super::options::OptionValue;
use super::transport::ConnTarget;

/// The settings remembered for one driver.
#[derive(Debug, Clone, Default)]
pub struct DriverSettings {
    pub target: ConnTarget,
    pub values: HashMap<String, OptionValue>,
}

/// Everything remembered about the loom connection.
#[derive(Debug, Clone, Default)]
pub struct LoomSettings {
    /// Name of the last selected driver.
    pub driver: Option<String>,
    /// Settings per driver, keyed by driver name.
    pub drivers: HashMap<String, DriverSettings>,
}

/// The app's config directory (`$XDG_CONFIG_HOME/liftplan`, `~/.config/liftplan`, or
/// `%APPDATA%\liftplan`), if one can be found.
pub fn config_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))?;
    Some(base.join("liftplan"))
}

fn settings_file() -> Option<PathBuf> {
    Some(config_dir()?.join("loom.conf"))
}

/// Make a value safe to store in one tab-separated field.
fn field(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

impl LoomSettings {
    /// Load the saved settings. Returns empty settings if there are none.
    pub fn load() -> Self {
        settings_file()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| Self::parse(&s))
            .unwrap_or_default()
    }

    fn parse(text: &str) -> Self {
        let mut out = LoomSettings::default();
        for line in text.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            match f.as_slice() {
                ["driver", name] => out.driver = Some(name.to_string()),
                ["target", driver, device, host, port] => {
                    let entry = out.drivers.entry(driver.to_string()).or_default();
                    entry.target.device = device.to_string();
                    entry.target.host = host.to_string();
                    entry.target.port = port.parse().unwrap_or(0);
                }
                ["option", driver, key, ty, value] => {
                    let v = match *ty {
                        "number" => value.parse().ok().map(OptionValue::Number),
                        "text" => Some(OptionValue::Text(value.to_string())),
                        "bool" => value.parse().ok().map(OptionValue::Bool),
                        "enum" => Some(OptionValue::Enum(value.to_string())),
                        _ => None,
                    };
                    if let Some(v) = v {
                        out.drivers
                            .entry(driver.to_string())
                            .or_default()
                            .values
                            .insert(key.to_string(), v);
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn render(&self) -> String {
        let mut s = String::new();
        if let Some(d) = &self.driver {
            s += &format!("driver\t{}\n", field(d));
        }
        let mut names: Vec<&String> = self.drivers.keys().collect();
        names.sort();
        for name in names {
            let d = &self.drivers[name];
            let n = field(name);
            s += &format!(
                "target\t{n}\t{}\t{}\t{}\n",
                field(&d.target.device),
                field(&d.target.host),
                d.target.port
            );
            let mut keys: Vec<&String> = d.values.keys().collect();
            keys.sort();
            for key in keys {
                let (ty, v) = match &d.values[key] {
                    OptionValue::Number(n) => ("number", n.to_string()),
                    OptionValue::Text(t) => ("text", field(t)),
                    OptionValue::Bool(b) => ("bool", b.to_string()),
                    OptionValue::Enum(e) => ("enum", field(e)),
                };
                s += &format!("option\t{n}\t{}\t{ty}\t{v}\n", field(key));
            }
        }
        s
    }

    /// Write the settings to disk. On error, log a warning and carry on.
    pub fn save(&self) {
        let Some(path) = settings_file() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&path, self.render()) {
            log::warn!("Could not save loom settings to {}: {e}", path.display());
        }
    }

    /// Lay the saved values for `driver` over its `defaults`. A saved value is
    /// used only if the driver still declares that key with the same value
    /// type. So a changed driver never gets an old or wrongly typed option.
    pub fn apply(
        &self,
        driver: &str,
        defaults: HashMap<String, OptionValue>,
    ) -> (ConnTarget, HashMap<String, OptionValue>) {
        let Some(saved) = self.drivers.get(driver) else {
            return (ConnTarget::default(), defaults);
        };
        let values = defaults
            .into_iter()
            .map(|(k, def)| {
                let v = match saved.values.get(&k) {
                    Some(v) if std::mem::discriminant(v) == std::mem::discriminant(&def) => {
                        v.clone()
                    }
                    _ => def,
                };
                (k, v)
            })
            .collect();
        (saved.target.clone(), values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_applies() {
        let mut s = LoomSettings {
            driver: Some("AVL Compu-Dobby II".into()),
            ..Default::default()
        };
        let mut d = DriverSettings::default();
        d.target.device = "/dev/ttyUSB0".into();
        d.target.port = 4000;
        d.values.insert("baud".into(), OptionValue::Number(19200.0));
        d.values.insert("shafts".into(), OptionValue::Text("wrong type".into()));
        s.drivers.insert("AVL Compu-Dobby II".into(), d);

        let back = LoomSettings::parse(&s.render());
        assert_eq!(back.driver.as_deref(), Some("AVL Compu-Dobby II"));

        let defaults = HashMap::from([
            ("baud".to_string(), OptionValue::Number(9600.0)),
            ("shafts".to_string(), OptionValue::Number(24.0)),
        ]);
        let (target, values) = back.apply("AVL Compu-Dobby II", defaults);
        assert_eq!(target.device, "/dev/ttyUSB0");
        assert_eq!(target.port, 4000);
        assert_eq!(values["baud"], OptionValue::Number(19200.0));
        // A saved value with the wrong type falls back to the default.
        assert_eq!(values["shafts"], OptionValue::Number(24.0));
    }
}
