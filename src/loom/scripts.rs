// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding loom driver scripts.
//!
//! The Compu-Dobby II driver is built into the binary and is always there.
//! More `*.lua` drivers are loaded from several `looms/` folders (see
//! [`search_dirs`]). This lets a user add support for another loom without
//! rebuilding.

use std::path::{Path, PathBuf};

use mlua::{Lua, Table};

use super::options::{self, OptionSpec};
use super::transport::TransportKind;

/// The Compu-Dobby II reference driver, bundled into the binary.
const BUILTIN_DOBBY2: &str = include_str!("../../looms/dobby2.lua");

/// A loom driver available to the UI.
#[derive(Debug, Clone)]
pub struct LoomScript {
    /// Display name shown in the picker.
    pub name: String,
    /// Source path, or `None` for the built-in driver.
    pub path: Option<PathBuf>,
    /// The Lua source.
    pub source: String,
    /// The transport this driver speaks over.
    pub transport: TransportKind,
    /// The options shown in the config window. The transport's own fields come
    /// first, then the options the driver declares.
    pub options: Vec<OptionSpec>,
}

/// A driver's declared `name`, `transport`, and `options`.
type Metadata = (Option<String>, TransportKind, Vec<OptionSpec>);

/// Read a driver's declared `name`, `transport`, and `options`. This runs its
/// source in a throwaway Lua VM. The name is `None` when the driver doesn't
/// declare one. The caller then uses the file name. Fails if the source
/// doesn't load or doesn't return a table.
fn read_metadata(source: &str) -> mlua::Result<Metadata> {
    let lua = Lua::new();
    let driver = lua.load(source).eval::<Table>()?;

    let name = driver
        .get::<String>("name")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let transport = driver
        .get::<String>("transport")
        .map(|s| TransportKind::parse(&s))
        .unwrap_or(TransportKind::Serial);

    let baud_default = driver
        .get::<Table>("config")
        .and_then(|c| c.get::<u32>("baud"))
        .unwrap_or(9600);

    let mut opts = transport.base_options(baud_default);
    if let Ok(declared) = driver.get::<Table>("options") {
        merge_options(&mut opts, options::parse_options(&declared));
    }
    Ok((name, transport, opts))
}

/// Add the driver's declared options after the transport's base options. A
/// declared option can use the same key as a base option. For example, a
/// driver can declare `baud` to set its own limits. It then replaces the base
/// option in place, so it shows up once, in the base position.
fn merge_options(base: &mut Vec<OptionSpec>, declared: Vec<OptionSpec>) {
    for spec in declared {
        match base.iter_mut().find(|b| b.key == spec.key) {
            Some(existing) => *existing = spec,
            None => base.push(spec),
        }
    }
}

/// Build a `LoomScript`. `fallback_name` is used only when the driver doesn't
/// declare its own `name`. It is the file stem, or the built-in driver's label.
/// Fails if the driver source doesn't load.
fn make_script(
    fallback_name: String,
    path: Option<PathBuf>,
    source: String,
) -> mlua::Result<LoomScript> {
    let (declared_name, transport, options) = read_metadata(&source)?;
    Ok(LoomScript {
        name: declared_name.unwrap_or(fallback_name),
        path,
        source,
        transport,
        options,
    })
}

/// The built-in Compu-Dobby II driver.
pub fn builtin() -> LoomScript {
    make_script(
        "AVL Compu-Dobby II".to_string(),
        None,
        BUILTIN_DOBBY2.to_string(),
    )
    .expect("the built-in driver loads (covered by tests)")
}

/// Read every `*.lua` file in `dir` as a driver. Files that can't be read are
/// skipped. Drivers that fail to load (syntax or runtime error) are skipped
/// with a warning.
fn scan(dir: &Path) -> Vec<LoomScript> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("lua") {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("driver")
            .to_string();
        match make_script(name, Some(path.clone()), source) {
            Ok(script) => out.push(script),
            Err(e) => log::warn!("skipping loom driver {}: {e}", path.display()),
        }
    }
    out
}

/// The folders searched for driver scripts, in order:
///
/// - `looms/` next to the program (portable and Windows installs)
/// - `../share/liftplan/looms/` relative to the program, for Unix installs.
///   For example, `/usr/local/bin/liftplan` → `/usr/local/share/liftplan/looms`.
/// - `../Resources/looms/` relative to the program, inside a macOS app bundle.
///   For example, `Liftplan.app/Contents/MacOS/liftplan` →
///   `Liftplan.app/Contents/Resources/looms`.
/// - `looms/` in the user's config folder (`~/.config/liftplan/looms`)
/// - `looms/` in the current folder (running from a source checkout)
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(bin) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        dirs.push(bin.join("looms"));
        if let Some(prefix) = bin.parent() {
            dirs.push(prefix.join("share").join("liftplan").join("looms"));
            dirs.push(prefix.join("Resources").join("looms"));
        }
    }
    if let Some(cfg) = super::settings::config_dir() {
        dirs.push(cfg.join("looms"));
    }
    dirs.push(PathBuf::from("looms"));
    dirs
}

/// Give every driver its own name. The picker shows drivers by name, and
/// their settings are saved by name. So an edited copy that kept the original
/// `M.name` would look the same and share its settings. The first driver found
/// keeps its name. Any later driver with the same name gets its file location
/// added, for example "AVL Compu-Dobby IV (~/.config/liftplan/looms/cd4.lua)".
fn make_names_unique(drivers: &mut [LoomScript]) {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut used: Vec<String> = Vec::new();
    for d in drivers.iter_mut() {
        if used.contains(&d.name) {
            let place = match &d.path {
                Some(p) => match home.as_deref().and_then(|h| p.strip_prefix(h).ok()) {
                    Some(rest) => format!("~/{}", rest.display()),
                    None => p.display().to_string(),
                },
                None => "built in".to_string(),
            };
            let base = format!("{} ({place})", d.name);
            // Two paths can't match, but be safe and count up if they do.
            let mut name = base.clone();
            let mut n = 2;
            while used.contains(&name) {
                name = format!("{base} {n}");
                n += 1;
            }
            d.name = name;
        }
        used.push(d.name.clone());
    }
}

/// All available drivers, sorted by name. This is the built-in driver plus any
/// found in the folders listed by [`search_dirs`].
pub fn discover() -> Vec<LoomScript> {
    let mut out = vec![builtin()];
    let builtin_sources: Vec<String> = out.iter().map(|s| s.source.clone()).collect();

    for dir in search_dirs() {
        out.extend(scan(&dir));
    }

    // Skip driver files we already have. A file can show up twice when two
    // search folders are the same folder. A file can also be an exact copy of
    // a built-in driver. One example is the repo's own looms/dobby2.lua, which
    // the built-in driver is compiled from.
    let mut seen: Vec<PathBuf> = Vec::new();
    out.retain(|s| match &s.path {
        None => true,
        Some(p) => {
            if builtin_sources.contains(&s.source) {
                return false;
            }
            let canon = p.canonicalize().unwrap_or_else(|_| p.clone());
            if seen.contains(&canon) {
                false
            } else {
                seen.push(canon);
                true
            }
        }
    });

    make_names_unique(&mut out);

    // Show the drivers in the picker in alphabetical order, ignoring case.
    // The order they were found in doesn't matter, and neither does which one
    // is built in.
    out.sort_by_key(|s| s.name.to_lowercase());

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loom::options::{OptionType, OptionValue};

    #[test]
    fn builtin_is_serial_with_a_baud_option() {
        let s = builtin();
        assert_eq!(s.transport, TransportKind::Serial);
        let baud = s
            .options
            .iter()
            .find(|o| o.key == "baud")
            .expect("baud option");
        assert!(matches!(baud.default, OptionValue::Number(n) if n == 9600.0));
    }

    #[test]
    fn declared_name_overrides_the_file_name() {
        let src = r#"
            local M = { name = "AVL Compu-Dobby IV / 4.5", transport = "serial" }
            function M.on_byte(loom, state, byte) end
            return M
        "#;
        let s = make_script("compudobby4".to_string(), None, src.to_string()).unwrap();
        assert_eq!(s.name, "AVL Compu-Dobby IV / 4.5");

        // Without a declared name, the fallback (file stem) is kept.
        let bare = r#"
            local M = { transport = "serial" }
            function M.on_byte(loom, state, byte) end
            return M
        "#;
        let b = make_script("myloom".to_string(), None, bare.to_string()).unwrap();
        assert_eq!(b.name, "myloom");
    }

    #[test]
    fn metadata_reads_transport_and_custom_options() {
        let src = r#"
            local M = { transport = "tcp" }
            M.options = {
              { key = "host_delay", label = "Delay", type = "number", default = 5, min = 0, max = 50 },
              { key = "invert", label = "Invert", type = "bool", default = true },
              { key = "shed", label = "Shed", type = "enum", default = "sinking",
                choices = { "rising", "sinking" } },
            }
            function M.on_byte(loom, state, byte) end
            return M
        "#;
        let (_name, transport, options) = read_metadata(src).unwrap();
        assert_eq!(transport, TransportKind::Tcp);

        // TCP adds no base options, so these are exactly the declared ones.
        let keys: Vec<&str> = options.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(keys, vec!["host_delay", "invert", "shed"]);

        let shed = options.iter().find(|o| o.key == "shed").unwrap();
        assert!(matches!(&shed.ty, OptionType::Enum { choices } if choices.len() == 2));
        assert_eq!(shed.default, OptionValue::Enum("sinking".to_string()));
    }

    #[test]
    fn declared_baud_replaces_the_base_option_in_place() {
        let src = r#"
            local M = { transport = "serial", config = { baud = 9600 } }
            M.options = {
              { key = "shafts", label = "Shafts", type = "number", default = 16 },
              { key = "baud", label = "Baud", type = "number", default = 1200,
                min = 300, max = 19200 },
            }
            function M.on_byte(loom, state, byte) end
            return M
        "#;
        let (_name, _transport, options) = read_metadata(src).unwrap();
        let keys: Vec<&str> = options.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(keys, vec!["baud", "shafts"]);
        let baud = &options[0];
        assert_eq!(baud.default, OptionValue::Number(1200.0));
        assert!(matches!(baud.ty, OptionType::Number { max: Some(m), .. } if m == 19200.0));
    }

    #[test]
    fn broken_drivers_are_skipped_by_scan() {
        let dir = std::env::temp_dir().join(format!("liftplan-scan-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = "local M = {}\nfunction M.on_byte() end\nreturn M\n";
        std::fs::write(dir.join("good.lua"), good).unwrap();
        std::fs::write(dir.join("syntax.lua"), "local M = {\n").unwrap();
        std::fs::write(dir.join("runtime.lua"), "error('boom')\n").unwrap();
        std::fs::write(dir.join("notatable.lua"), "return 42\n").unwrap();

        let names: Vec<String> = scan(&dir).into_iter().map(|s| s.name).collect();
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(names, vec!["good".to_string()]);
    }

    #[test]
    fn every_shipped_driver_loads() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("looms");
        let lua_files = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("lua"))
            .count();
        assert_eq!(scan(&dir).len(), lua_files);
        // scan skips the template, but it must still be valid Lua.
        let template = std::fs::read_to_string(dir.join("template.lua.example")).unwrap();
        read_metadata(&template).expect("template loads");
    }

    /// Two drivers with the same name get told apart. The first keeps its
    /// name, so its saved settings still match.
    #[test]
    fn duplicate_names_get_the_file_location() {
        let mut a = builtin();
        a.name = "Loom".into();
        let mut b = a.clone();
        b.path = Some(PathBuf::from("/opt/looms/copy.lua"));
        let mut c = a.clone();
        c.name = "Other".into();
        let mut list = vec![a, b, c];
        make_names_unique(&mut list);
        assert_eq!(list[0].name, "Loom");
        assert_eq!(list[1].name, "Loom (/opt/looms/copy.lua)");
        assert_eq!(list[2].name, "Other");
    }
}
