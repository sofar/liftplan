// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::BTreeSet;

use crate::model::wif::{Units, WifData};

/// Add `Units`, `Spacing` and `Thickness` keylines to a WARP or WEFT section
/// when the draft has metrics. The spec requires `Units` whenever spacing or
/// thickness is present. So we always write it then, with Inches as the
/// default.
fn push_metric_keys(
    out: &mut String,
    present: bool,
    units: Option<Units>,
    spacing: Option<f32>,
    thickness: Option<f32>,
) {
    if !present {
        return;
    }
    out.push_str(&format!("Units={}\n", units.unwrap_or(Units::Inches).as_str()));
    if let Some(s) = spacing {
        out.push_str(&format!("Spacing={}\n", s));
    }
    if let Some(t) = thickness {
        out.push_str(&format!("Thickness={}\n", t));
    }
}

/// Append a per-thread decimal override section if it has any entries.
fn push_override_section(out: &mut String, header: &str, entries: &[(usize, f32)]) {
    if entries.is_empty() {
        return;
    }
    out.push_str(&format!("[{}]\n", header));
    for (idx, value) in entries {
        out.push_str(&format!("{}={}\n", idx, value));
    }
    out.push('\n');
}

/// Append a section of key lines in the order given.
fn push_pairs_section(out: &mut String, header: &str, pairs: &[(String, String)]) {
    out.push_str(&format!("[{}]\n", header));
    for (key, value) in pairs {
        out.push_str(&format!("{}={}\n", key, value));
    }
    out.push('\n');
}

/// The color table entries to save, sorted by index. The editor fills empty
/// palette slots with defaults, and those should not be saved. So a color is
/// written when the draft uses it. It is also written when it differs from
/// the default for its slot, which keeps palette edits.
fn colors_to_write(wif: &WifData) -> Vec<(usize, (u16, u16, u16))> {
    let used: BTreeSet<usize> = [wif.warp_color_idx, wif.weft_color_idx]
        .into_iter()
        .chain(wif.warp_colors.iter().copied())
        .chain(wif.weft_colors.iter().copied())
        .collect();
    let mut colors: Vec<(usize, (u16, u16, u16))> = wif
        .color_table
        .iter()
        .filter(|(idx, rgb)| used.contains(idx) || wif.default_palette_raw(**idx) != Some(**rgb))
        .map(|(&idx, &rgb)| (idx, rgb))
        .collect();
    colors.sort_by_key(|(idx, _)| *idx);
    colors
}

/// Write WifData as a string in standard WIF format.
pub fn write_wif(wif: &WifData) -> String {
    let mut out = String::new();
    let m = &wif.metrics;

    // [TIEUP] and [TREADLING] are each written when they have data. A
    // floor-loom draft has both, and they define it. It also gets a [LIFTPLAN]
    // built from them. Any other draft writes its stored lift plan as it is.
    // That is the native form for a dobby. The pick count is the number of
    // weft threads. It comes from whichever part drives the draft.
    let write_tieup = !wif.tieup.is_empty();
    let write_treadling = !wif.treadling.is_empty();
    let floor_loom = write_tieup && write_treadling;
    let write_liftplan = !floor_loom && !wif.liftplan.is_empty();
    let picks = if floor_loom {
        wif.treadling.len()
    } else {
        wif.liftplan.len().max(wif.treadling.len())
    };
    let colors = colors_to_write(wif);
    let has_colors = !colors.is_empty();
    let has_text = wif.title.is_some() || wif.author.is_some() || !wif.text_extra.is_empty();
    let has_notes = !wif.notes.is_empty();

    // Per-thread color overrides. We only write entries that differ from the
    // WARP or WEFT default color index. Spec §1.3 lets a writer leave out any
    // keyline that equals its default.
    let warp_overrides: Vec<(usize, usize)> = wif
        .warp_colors
        .iter()
        .enumerate()
        .filter(|(_, &c)| c != wif.warp_color_idx)
        .map(|(i, &c)| (i + 1, c))
        .collect();
    let weft_overrides: Vec<(usize, usize)> = wif
        .weft_colors
        .iter()
        .enumerate()
        .filter(|(_, &c)| c != wif.weft_color_idx)
        .map(|(i, &c)| (i + 1, c))
        .collect();

    // WIF header
    out.push_str("[WIF]\n");
    out.push_str("Version=1.1\n");
    for (key, value) in &wif.wif_extra {
        out.push_str(&format!("{}={}\n", key, value));
    }
    out.push_str("Source Program=Liftplan\n");
    out.push_str(concat!("Source Version=", env!("CARGO_PKG_VERSION"), "\n\n"));

    // CONTENTS. List exactly the sections we write.
    out.push_str("[CONTENTS]\n");
    out.push_str("COLOR PALETTE=true\n");
    if has_text {
        out.push_str("TEXT=true\n");
    }
    if has_notes {
        out.push_str("NOTES=true\n");
    }
    out.push_str("WEAVING=true\n");
    out.push_str("WARP=true\n");
    out.push_str("WEFT=true\n");
    if has_colors {
        out.push_str("COLOR TABLE=true\n");
    }
    out.push_str("THREADING=true\n");
    if write_tieup {
        out.push_str("TIEUP=true\n");
    }
    if write_treadling {
        out.push_str("TREADLING=true\n");
    }
    // Every draft gets a lift plan, as the spec recommends. Dobby drafts write
    // theirs directly. Floor-loom drafts build one from the tie-up.
    if write_liftplan || floor_loom {
        out.push_str("LIFTPLAN=true\n");
    }
    if !warp_overrides.is_empty() {
        out.push_str("WARP COLORS=true\n");
    }
    if !weft_overrides.is_empty() {
        out.push_str("WEFT COLORS=true\n");
    }
    if !m.warp_spacing_overrides.is_empty() {
        out.push_str("WARP SPACING=true\n");
    }
    if !m.weft_spacing_overrides.is_empty() {
        out.push_str("WEFT SPACING=true\n");
    }
    if !m.warp_thickness_overrides.is_empty() {
        out.push_str("WARP THICKNESS=true\n");
    }
    if !m.weft_thickness_overrides.is_empty() {
        out.push_str("WEFT THICKNESS=true\n");
    }
    // Flags for sections we don't use, as the file had them.
    for (key, value) in &wif.extra_contents {
        out.push_str(&format!("{}={}\n", key, value));
    }
    out.push('\n');

    // TEXT
    if has_text {
        out.push_str("[TEXT]\n");
        if let Some(title) = &wif.title {
            out.push_str(&format!("Title={}\n", title));
        }
        if let Some(author) = &wif.author {
            out.push_str(&format!("Author={}\n", author));
        }
        for (key, value) in &wif.text_extra {
            out.push_str(&format!("{}={}\n", key, value));
        }
        out.push('\n');
    }

    // NOTES
    if has_notes {
        push_pairs_section(&mut out, "NOTES", &wif.notes);
    }

    // WEAVING
    out.push_str("[WEAVING]\n");
    out.push_str(&format!(
        "Rising Shed={}\n",
        if wif.rising_shed { "true" } else { "false" }
    ));
    out.push_str(&format!("Treadles={}\n", wif.treadles));
    out.push_str(&format!("Shafts={}\n\n", wif.shafts));

    // WARP
    out.push_str("[WARP]\n");
    out.push_str(&format!("Threads={}\n", wif.threading.len()));
    out.push_str(&format!("Color={}\n", wif.warp_color_idx));
    push_metric_keys(
        &mut out,
        m.has_warp(),
        m.warp_units,
        m.warp_spacing,
        m.warp_thickness,
    );
    out.push('\n');

    // WEFT
    out.push_str("[WEFT]\n");
    out.push_str(&format!("Threads={}\n", picks));
    out.push_str(&format!("Color={}\n", wif.weft_color_idx));
    push_metric_keys(
        &mut out,
        m.has_weft(),
        m.weft_units,
        m.weft_spacing,
        m.weft_thickness,
    );
    out.push('\n');

    // THREADING
    out.push_str("[THREADING]\n");
    for (i, shaft) in wif.threading.iter().enumerate() {
        out.push_str(&format!("{}={}\n", i + 1, shaft));
    }
    out.push('\n');

    if write_tieup {
        out.push_str("[TIEUP]\n");
        let mut treadle_keys: Vec<usize> = wif.tieup.keys().copied().collect();
        treadle_keys.sort();
        for treadle in treadle_keys {
            let shafts: Vec<String> = wif.tieup[&treadle].iter().map(|s| s.to_string()).collect();
            out.push_str(&format!("{}={}\n", treadle, shafts.join(",")));
        }
        out.push('\n');
    }
    if write_treadling {
        out.push_str("[TREADLING]\n");
        // A pick with several treadles is written as a list ("5=1,3"). Picks
        // with no treadle are left out. [WEFT] Threads keeps the pick count.
        for (i, treadles) in wif.treadling.iter().enumerate() {
            if !treadles.is_empty() {
                let list: Vec<String> = treadles.iter().map(|t| t.to_string()).collect();
                out.push_str(&format!("{}={}\n", i + 1, list.join(",")));
            }
        }
        out.push('\n');
    }

    // LIFTPLAN lists the shafts raised for each pick. A dobby draft writes its
    // stored lift plan. A floor-loom draft builds one from the tie-up. The
    // Rising Shed flag says how to read both, so we don't invert anything here.
    if write_liftplan || floor_loom {
        out.push_str("[LIFTPLAN]\n");
        for pick in 0..picks {
            let shafts: BTreeSet<usize> = if floor_loom {
                // The shafts that all of this pick's treadles lift together.
                wif.treadling[pick]
                    .iter()
                    .filter_map(|t| wif.tieup.get(t))
                    .flatten()
                    .copied()
                    .collect()
            } else {
                wif.liftplan.get(pick).cloned().unwrap_or_default()
            };
            let list: Vec<String> = shafts.iter().map(|s| s.to_string()).collect();
            out.push_str(&format!("{}={}\n", pick + 1, list.join(",")));
        }
        out.push('\n');
    }

    // WARP COLORS and WEFT COLORS are sparse. They hold only the overrides
    // that differ from the default.
    if !warp_overrides.is_empty() {
        out.push_str("[WARP COLORS]\n");
        for (end, color) in &warp_overrides {
            out.push_str(&format!("{}={}\n", end, color));
        }
        out.push('\n');
    }
    if !weft_overrides.is_empty() {
        out.push_str("[WEFT COLORS]\n");
        for (pick, color) in &weft_overrides {
            out.push_str(&format!("{}={}\n", pick, color));
        }
        out.push('\n');
    }

    // WARP/WEFT SPACING and THICKNESS overrides
    push_override_section(&mut out, "WARP SPACING", &m.warp_spacing_overrides);
    push_override_section(&mut out, "WEFT SPACING", &m.weft_spacing_overrides);
    push_override_section(&mut out, "WARP THICKNESS", &m.warp_thickness_overrides);
    push_override_section(&mut out, "WEFT THICKNESS", &m.weft_thickness_overrides);

    // COLOR TABLE
    if has_colors {
        out.push_str("[COLOR TABLE]\n");
        for (idx, (r, g, b)) in &colors {
            out.push_str(&format!("{}={},{},{}\n", idx, r, g, b));
        }
        out.push('\n');
    }

    // COLOR PALETTE
    out.push_str("[COLOR PALETTE]\n");
    out.push_str(&format!("Range=0,{}\n", wif.palette_range));
    out.push_str(&format!("Entries={}\n\n", colors.len()));

    // Sections we don't use go last, in the order the file had them.
    for (name, pairs) in &wif.extra_sections {
        push_pairs_section(&mut out, name, pairs);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wif_io::parser::parse_wif;

    /// Every vendored fixture must survive a write → read round trip intact.
    #[test]
    fn every_fixture_round_trips() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/wif");
        let mut count = 0;
        for entry in std::fs::read_dir(dir).expect("fixture dir") {
            let path = entry.expect("dir entry").path();
            if path.extension().is_none_or(|e| e != "wif") {
                continue;
            }
            let content = std::fs::read_to_string(&path).expect("read fixture");
            let wif = parse_wif(&content).expect("Failed to parse");
            let mut wif2 =
                parse_wif(&write_wif(&wif)).expect("Failed to parse round-tripped WIF");
            // Floor-loom drafts also gain a [LIFTPLAN] on save. Another test
            // covers that. Everything else must come back unchanged.
            if wif.liftplan.is_empty() {
                wif2.liftplan.clear();
            }
            assert_eq!(wif, wif2, "{} changed in round trip", path.display());
            count += 1;
        }
        assert!(count > 0, "no fixtures in {dir}");
    }
}
