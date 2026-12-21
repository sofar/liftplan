// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::{BTreeSet, HashMap};

use anyhow::{bail, Context, Result};

use crate::model::wif::{ThreadMetrics, Units, WifData, MAX_SHAFTS, MAX_THREADS, MAX_TREADLES};

/// Parse WIF text into WifData.
///
/// WIF needs its own parser. Section names can contain spaces (for example
/// "COLOR TABLE"), and keys can be numbers. Standard INI crates don't handle
/// these well.
pub fn parse_wif(content: &str) -> Result<WifData> {
    let (sections, section_order) = parse_sections(content);

    // WEAVING section
    let weaving = sections
        .get("WEAVING")
        .context("Missing [WEAVING] section")?;
    let shafts: usize = get_value(weaving, "Shafts").context("Missing Shafts in [WEAVING]")?;
    check_cap("[WEAVING] Shafts", shafts, MAX_SHAFTS)?;
    // Treadles is optional here. Dobby drafts with only a lift plan often leave
    // it out. If it is missing, we work it out below from the tie-up and
    // treadling.
    let declared_treadles: Option<usize> = get_value(weaving, "Treadles");
    if let Some(t) = declared_treadles {
        check_cap("[WEAVING] Treadles", t, MAX_TREADLES)?;
    }
    let rising_shed: bool = get_value_str(weaving, "Rising Shed")
        // WIF booleans can be true/false, yes/no, on/off, or 1/0. Any comment is
        // stripped first.
        .map(|s| {
            let v = strip_comment(s).to_ascii_lowercase();
            matches!(v.as_str(), "true" | "yes" | "on" | "1")
        })
        .unwrap_or(true);

    // The declared thread counts set the length of sparse sections (spec §1.3).
    let warp_threads: Option<usize> = sections.get("WARP").and_then(|s| get_value(s, "Threads"));
    let weft_threads: Option<usize> = sections.get("WEFT").and_then(|s| get_value(s, "Threads"));
    if let Some(n) = warp_threads {
        check_cap("[WARP] Threads", n, MAX_THREADS)?;
    }
    if let Some(n) = weft_threads {
        check_cap("[WEFT] Threads", n, MAX_THREADS)?;
    }

    // THREADING section. Each end has one shaft. Missing ends get 0, which
    // means unthreaded.
    let threading_sec = sections
        .get("THREADING")
        .context("Missing [THREADING] section")?;
    let ends = section_len("THREADING", warp_threads, threading_sec)?;
    let threading = parse_indexed("THREADING", threading_sec, ends, 0);

    // TIEUP section. It is optional. Dobby drafts with only a lift plan leave
    // it out. Bad lines are skipped with a warning, as in every other section.
    let mut tieup: HashMap<usize, BTreeSet<usize>> = HashMap::new();
    if let Some(tieup_sec) = sections.get("TIEUP") {
        for (key, value) in tieup_sec {
            let Ok(treadle) = key.trim().parse::<usize>() else {
                log::warn!("WIF [TIEUP]: skipping line with non-numeric key {key:?}");
                continue;
            };
            if treadle > MAX_TREADLES {
                log::warn!("WIF [TIEUP]: skipping treadle {treadle} (above limit {MAX_TREADLES})");
                continue;
            }
            match parse_shaft_list(value) {
                Ok(set) => {
                    tieup.insert(treadle, set);
                }
                Err(_) => log::warn!("WIF [TIEUP]: skipping {key}={value:?}: invalid shaft list"),
            }
        }
    }

    // TREADLING section. It is optional. Dobby drafts with only a lift plan
    // leave it out. A pick can list several treadles ("5=1,3"), as with a
    // skeleton tie-up. Missing picks press no treadle.
    let treadling = match sections.get("TREADLING") {
        Some(sec) => parse_set_rows("TREADLING", sec, section_len("TREADLING", weft_threads, sec)?),
        None => Vec::new(),
    };

    // LIFTPLAN section. It is optional. It lists the shafts raised for each
    // pick, which is the native form for a dobby.
    let liftplan = match sections.get("LIFTPLAN") {
        Some(sec) => parse_set_rows("LIFTPLAN", sec, section_len("LIFTPLAN", weft_threads, sec)?),
        None => Vec::new(),
    };

    // Use the declared treadle count if there is one. Otherwise use the highest
    // treadle that the tie-up or treadling uses. That is 0 for a draft with
    // only a lift plan.
    let treadles = match declared_treadles {
        Some(t) => t,
        None => {
            let used = tieup
                .keys()
                .copied()
                .chain(treadling.iter().flatten().copied())
                .max()
                .unwrap_or(0);
            check_cap("treadle index in [TIEUP]/[TREADLING]", used, MAX_TREADLES)?;
            used
        }
    };

    // COLOR TABLE (optional)
    let mut color_table: HashMap<usize, (u16, u16, u16)> = HashMap::new();
    if let Some(ct_sec) = sections.get("COLOR TABLE") {
        for (key, value) in ct_sec {
            let Ok(idx) = key.trim().parse::<usize>() else {
                log::warn!("WIF [COLOR TABLE]: skipping line with non-numeric key {key:?}");
                continue;
            };
            let parts: std::result::Result<Vec<u16>, _> = strip_comment(value)
                .split(',')
                .map(|s| s.trim().parse::<u16>())
                .collect();
            match parts {
                Ok(p) if p.len() >= 3 => {
                    color_table.insert(idx, (p[0], p[1], p[2]));
                }
                _ => log::warn!("WIF [COLOR TABLE]: skipping {key}={value:?}: expected r,g,b integers"),
            }
        }
    }

    // COLOR PALETTE (optional)
    let mut palette_range: u16 = 255;
    if let Some(cp_sec) = sections.get("COLOR PALETTE") {
        if let Some(range_str) = get_value_str(cp_sec, "Range") {
            let parts: Vec<&str> = strip_comment(range_str).split(',').collect();
            if parts.len() >= 2 {
                if let Ok(max) = parts[1].trim().parse::<u16>() {
                    palette_range = max;
                }
            }
        }
    }

    // WARP / WEFT colors (optional)
    let warp_color_idx = sections
        .get("WARP")
        .and_then(|s| get_value(s, "Color"))
        .unwrap_or(1);
    let weft_color_idx = sections
        .get("WEFT")
        .and_then(|s| get_value(s, "Color"))
        .unwrap_or(2);

    let picks = if !treadling.is_empty() {
        treadling.len()
    } else {
        liftplan.len()
    };

    // Per-thread colors are optional. Missing ends and picks use the default
    // color index from WARP or WEFT.
    let warp_colors = match sections.get("WARP COLORS") {
        Some(sec) => parse_indexed("WARP COLORS", sec, threading.len(), warp_color_idx),
        None => vec![warp_color_idx; threading.len()],
    };
    let weft_colors = match sections.get("WEFT COLORS") {
        Some(sec) => parse_indexed("WEFT COLORS", sec, picks, weft_color_idx),
        None => vec![weft_color_idx; picks],
    };

    // TEXT metadata is optional. Title and Author are free text, where ';' is
    // a plain character. So we don't strip comments from them.
    let title = sections
        .get("TEXT")
        .and_then(|s| get_value_str(s, "Title"))
        .map(|s| s.to_string());
    let author = sections
        .get("TEXT")
        .and_then(|s| get_value_str(s, "Author"))
        .map(|s| s.to_string());

    // Other [TEXT] keys, such as Address or EMail. They are kept as they are
    // so a save writes them back.
    let text_extra = sections
        .get("TEXT")
        .map(|s| keys_except(s, &["Title", "Author"]))
        .unwrap_or_default();
    // [WIF] keys that the writer doesn't make itself, such as Date.
    let wif_extra = sections
        .get("WIF")
        .map(|s| keys_except(s, &["Version", "Source Program", "Source Version"]))
        .unwrap_or_default();
    let notes = sections.get("NOTES").cloned().unwrap_or_default();

    // Sections we don't use are kept in file order, so a save writes them
    // back. Their [CONTENTS] lines are kept too.
    let extra_sections: Vec<(String, Vec<(String, String)>)> = section_order
        .iter()
        .filter(|(upper, _)| !KNOWN_SECTIONS.contains(&upper.as_str()))
        .map(|(upper, spelled)| (spelled.clone(), sections[upper].clone()))
        .collect();
    let extra_contents: Vec<(String, String)> = sections
        .get("CONTENTS")
        .map(|pairs| {
            pairs
                .iter()
                .filter(|(k, _)| {
                    let name = normalize_name(k).to_uppercase();
                    extra_sections.iter().any(|(n, _)| n.to_uppercase() == name)
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();

    // Warp and weft sett. Each side has units and a default spacing and
    // thickness. Per-thread overrides come from their own sections.
    let metrics = ThreadMetrics {
        warp_units: sections.get("WARP").and_then(|s| get_value_str(s, "Units")).and_then(parse_units),
        weft_units: sections.get("WEFT").and_then(|s| get_value_str(s, "Units")).and_then(parse_units),
        warp_spacing: sections.get("WARP").and_then(|s| get_value(s, "Spacing")),
        weft_spacing: sections.get("WEFT").and_then(|s| get_value(s, "Spacing")),
        warp_thickness: sections.get("WARP").and_then(|s| get_value(s, "Thickness")),
        weft_thickness: sections.get("WEFT").and_then(|s| get_value(s, "Thickness")),
        warp_spacing_overrides: sections.get("WARP SPACING").map(|s| parse_decimal_overrides(s)).unwrap_or_default(),
        weft_spacing_overrides: sections.get("WEFT SPACING").map(|s| parse_decimal_overrides(s)).unwrap_or_default(),
        warp_thickness_overrides: sections.get("WARP THICKNESS").map(|s| parse_decimal_overrides(s)).unwrap_or_default(),
        weft_thickness_overrides: sections.get("WEFT THICKNESS").map(|s| parse_decimal_overrides(s)).unwrap_or_default(),
    };

    Ok(WifData {
        shafts,
        treadles,
        rising_shed,
        threading,
        tieup,
        treadling,
        liftplan,
        color_table,
        palette_range,
        warp_color_idx,
        weft_color_idx,
        warp_colors,
        weft_colors,
        title,
        author,
        text_extra,
        wif_extra,
        notes,
        extra_sections,
        extra_contents,
        metrics,
    })
}

/// Sections the parser reads itself. Any other section is kept in
/// `WifData::extra_sections`.
const KNOWN_SECTIONS: &[&str] = &[
    "WIF",
    "CONTENTS",
    "TEXT",
    "NOTES",
    "WEAVING",
    "WARP",
    "WEFT",
    "COLOR PALETTE",
    "COLOR TABLE",
    "THREADING",
    "TIEUP",
    "TREADLING",
    "LIFTPLAN",
    "WARP COLORS",
    "WEFT COLORS",
    "WARP SPACING",
    "WEFT SPACING",
    "WARP THICKNESS",
    "WEFT THICKNESS",
];

/// Return the key lines whose key isn't in `skip`. Key matching ignores case.
fn keys_except(pairs: &[(String, String)], skip: &[&str]) -> Vec<(String, String)> {
    pairs
        .iter()
        .filter(|(k, _)| !skip.iter().any(|s| k.eq_ignore_ascii_case(s)))
        .cloned()
        .collect()
}

/// Parse a `Units` keyword. WIF 1.1 deprecates `Decipoints`, but we keep it
/// as its own unit. That way spacing and thickness values round-trip unchanged.
fn parse_units(s: &str) -> Option<Units> {
    match strip_comment(s).to_ascii_lowercase().as_str() {
        "inches" => Some(Units::Inches),
        "centimeters" => Some(Units::Centimeters),
        "decipoints" => Some(Units::Decipoints),
        other => {
            log::warn!("WIF: ignoring unknown Units={other:?}");
            None
        }
    }
}

/// Return a clear error when a count from the file is over a sanity limit.
/// This stops bad or hostile files from causing huge allocations.
fn check_cap(field: &str, value: usize, max: usize) -> Result<()> {
    if value > max {
        bail!("{field}={value} exceeds the supported maximum of {max}");
    }
    Ok(())
}

/// Parse a per-thread decimal override section into sorted (index, value) pairs.
/// Inline comments are stripped. Lines that don't parse are skipped.
fn parse_decimal_overrides(pairs: &[(String, String)]) -> Vec<(usize, f32)> {
    let mut v: Vec<(usize, f32)> = pairs
        .iter()
        .filter_map(|(k, val)| {
            let parsed = k
                .trim()
                .parse::<usize>()
                .ok()
                .zip(strip_comment(val).parse::<f32>().ok());
            if parsed.is_none() {
                log::warn!("WIF: skipping unparseable override line {k}={val:?}");
            }
            parsed
        })
        .collect();
    v.sort_by_key(|(i, _)| *i);
    v
}

/// Decode WIF bytes to text. Try UTF-8 first, and fall back to ISO-8859-1
/// (Latin-1). A leading UTF-8 BOM is stripped (spec §1.1).
pub fn decode_wif_bytes(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.strip_prefix('\u{feff}').unwrap_or(s).to_string(),
        // In ISO-8859-1 each byte maps directly to the matching code point.
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

/// Parse WIF content from raw bytes. Decoding is lenient.
pub fn parse_wif_bytes(bytes: &[u8]) -> Result<WifData> {
    parse_wif(&decode_wif_bytes(bytes))
}

/// Read and parse a WIF file from disk. Latin-1 files that aren't valid UTF-8
/// also work.
pub fn read_wif_file(path: impl AsRef<std::path::Path>) -> Result<WifData> {
    let bytes = std::fs::read(path).context("reading WIF file")?;
    parse_wif_bytes(&bytes)
}

/// Parse WIF text into sections. Each section name maps to a
/// Vec<(key, value)>. The map keys are the names in upper case. The second
/// value lists each section once, in file order. It gives the upper case name
/// and the name as spelled in the file.
///
/// Line endings can be CRLF, LF, or bare CR (classic Mac). A section header
/// can have a trailing `; comment` and spaces inside the brackets.
type SectionMap = HashMap<String, Vec<(String, String)>>;

fn parse_sections(content: &str) -> (SectionMap, Vec<(String, String)>) {
    let mut sections: SectionMap = HashMap::new();
    let mut order: Vec<(String, String)> = Vec::new();
    let mut current_section: Option<String> = None;

    // str::lines() splits on \n and \r\n only, so normalize lone \r first.
    let content = content.replace("\r\n", "\n").replace('\r', "\n");
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(spelled) = section_header(line) {
            let name = spelled.to_uppercase();
            if !sections.contains_key(&name) {
                order.push((name.clone(), spelled));
            }
            current_section = Some(name.clone());
            sections.entry(name).or_default();
            continue;
        }
        if let Some(ref section) = current_section {
            if let Some((key, value)) = line.split_once('=') {
                sections
                    .entry(section.clone())
                    .or_default()
                    .push((key.trim().to_string(), value.trim().to_string()));
            }
        }
    }
    (sections, order)
}

/// Recognize a `[SECTION NAME]` header line. A trailing comment and spaces
/// inside the brackets are allowed. Returns the name trimmed, with the case
/// from the file. Runs of whitespace inside the name become single spaces.
fn section_header(line: &str) -> Option<String> {
    let rest = line.strip_prefix('[')?;
    let close = rest.find(']')?;
    let after = rest[close + 1..].trim();
    if !(after.is_empty() || after.starts_with(';')) {
        return None;
    }
    Some(normalize_name(&rest[..close]))
}

/// Trim a section name and turn runs of whitespace into single spaces.
fn normalize_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Get a number or boolean from a section's key-value pairs. Key matching
/// ignores case. Inline `; comments` are stripped first, since the spec allows
/// them on such values. For example, `Spacing=0.05 ;20 ends per inch`.
fn get_value<T: std::str::FromStr>(pairs: &[(String, String)], key: &str) -> Option<T> {
    get_value_str(pairs, key).and_then(|s| strip_comment(s).parse().ok())
}

/// Get a string value from a section's key-value pairs. Key matching ignores
/// case.
fn get_value_str<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    let key_lower = key.to_lowercase();
    pairs
        .iter()
        .find(|(k, _)| k.to_lowercase() == key_lower)
        .map(|(_, v)| v.as_str())
}

/// Strip an inline comment. Everything from the first `;` on is dropped.
///
/// The WIF spec allows this for numbers and booleans. Don't use it on free
/// text values, where `;` is a plain character.
fn strip_comment(value: &str) -> &str {
    match value.find(';') {
        Some(i) => value[..i].trim(),
        None => value.trim(),
    }
}

/// Parse a comma-separated list of shafts (or treadles) into a set. An inline
/// comment is dropped. `0` means "unused" and is skipped.
fn parse_shaft_list(value: &str) -> Result<BTreeSet<usize>> {
    let mut set = BTreeSet::new();
    for part in strip_comment(value).split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let n: usize = part.parse().context("Invalid shaft/treadle value")?;
        if n != 0 {
            set.insert(n);
        }
    }
    Ok(set)
}

/// Work out the length of a row section. Start from the declared thread count,
/// or 0 if there is none. Then grow it to the highest index in the section, so
/// indices past the declared count still load. Returns an error if the result
/// is over [`MAX_THREADS`]. A key too large for `usize` also counts as over.
fn section_len(section: &str, declared: Option<usize>, pairs: &[(String, String)]) -> Result<usize> {
    let mut max_key = 0usize;
    for (k, _) in pairs {
        let k = k.trim();
        match k.parse::<usize>() {
            Ok(n) => max_key = max_key.max(n),
            // The key is all digits but won't parse, so it overflowed usize.
            Err(_) if !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit()) => {
                bail!("[{section}] key {k} exceeds the supported maximum of {MAX_THREADS}")
            }
            Err(_) => {}
        }
    }
    if max_key > MAX_THREADS {
        bail!("[{section}] key {max_key} exceeds the supported maximum of {MAX_THREADS}");
    }
    Ok(declared.unwrap_or(0).max(max_key))
}

/// Parse a 1-based indexed section into a dense vector of length `n`. This is
/// used for threading, treadling, and the warp and weft colors. The vector
/// starts filled with `default`. A cell with a list keeps its first value.
/// Inline comments are stripped. Keys out of range are ignored.
fn parse_indexed(section: &str, pairs: &[(String, String)], n: usize, default: usize) -> Vec<usize> {
    let mut v = vec![default; n];
    for (key, value) in pairs {
        let Ok(idx) = key.trim().parse::<usize>() else {
            log::warn!("WIF [{section}]: skipping line with non-numeric key {key:?}");
            continue;
        };
        if idx < 1 || idx > n {
            log::warn!("WIF [{section}]: skipping out-of-range index {idx}");
            continue;
        }
        let first = strip_comment(value).split(',').next().unwrap_or("").trim();
        match first.parse::<usize>() {
            Ok(x) => v[idx - 1] = x,
            Err(_) => log::warn!("WIF [{section}]: skipping {key}={value:?}: not an integer"),
        }
    }
    v
}

/// Parse a `[LIFTPLAN]` section into a dense vector of length `n`. Each entry
/// is the set of shafts raised for that pick. Missing picks get an empty set.
/// Keys out of range are ignored.
fn parse_set_rows(section: &str, pairs: &[(String, String)], n: usize) -> Vec<BTreeSet<usize>> {
    let mut v = vec![BTreeSet::new(); n];
    for (key, value) in pairs {
        let Ok(idx) = key.trim().parse::<usize>() else {
            log::warn!("WIF [{section}]: skipping line with non-numeric key {key:?}");
            continue;
        };
        if idx < 1 || idx > n {
            log::warn!("WIF [{section}]: skipping out-of-range index {idx}");
            continue;
        }
        match parse_shaft_list(value) {
            Ok(set) => v[idx - 1] = set,
            Err(_) => log::warn!("WIF [{section}]: skipping {key}={value:?}: invalid number list"),
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The WIF 1.1 spec's own reference example, checked field by field.
    #[test]
    fn parses_spec_reference_example() {
        let content = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/wif/twill-color-and-weave.wif"
        ))
        .expect("fixture tests/wif/twill-color-and-weave.wif");
        let wif = parse_wif(&content).expect("Failed to parse WIF");

        assert_eq!(wif.shafts, 4);
        assert_eq!(wif.treadles, 4);
        assert!(wif.rising_shed);
        assert_eq!(wif.palette_range, 255);
        assert_eq!(wif.color_table.get(&1), Some(&(32, 32, 32)));
        assert_eq!(wif.color_table.get(&2), Some(&(240, 240, 240)));
        assert_eq!(wif.warp_color_idx, 1);
        assert_eq!(wif.weft_color_idx, 2);

        assert_eq!(wif.threading, vec![1, 2, 3, 4, 1, 2, 3, 4]);
        let treadles: Vec<Vec<usize>> = wif.treadling.iter().map(|s| s.iter().copied().collect()).collect();
        assert_eq!(treadles, [1, 2, 3, 4, 1, 2, 3, 4].map(|t| vec![t]));
        for (treadle, shafts) in [(1, [1, 2]), (2, [2, 3]), (3, [3, 4]), (4, [1, 4])] {
            assert_eq!(wif.tieup[&treadle], shafts.into_iter().collect(), "treadle {treadle}");
        }

        // Per-thread color overrides. Even ends are light and odd picks are dark.
        assert_eq!(wif.warp_colors[1], 2);
        assert_eq!(wif.weft_colors[0], 1);
    }
}

#[cfg(test)]
mod bool_tests {
    use super::*;

    #[test]
    fn rising_shed_accepts_spec_booleans_and_comments() {
        for (val, want) in [
            ("true", true),
            ("yes", true),
            ("On", true),
            ("1", true),
            ("true ;rising", true),
            ("false", false),
            ("no", false),
            ("0 ;sinking", false),
        ] {
            let wif = parse_wif(&format!(
                "[WIF]\nVersion=1.1\n[WEAVING]\nShafts=4\nTreadles=4\nRising Shed={val}\n[THREADING]\n1=1\n[TIEUP]\n1=1\n[TREADLING]\n1=1\n"
            ))
            .unwrap();
            assert_eq!(wif.rising_shed, want, "Rising Shed={val}");
        }
    }
}
