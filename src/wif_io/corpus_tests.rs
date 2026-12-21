// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests that run over the vendored `.wif` fixtures in `tests/wif/`.
//!
//! They check that we follow the WIF 1.1 spec. Cases include inline comments
//! and cells with lists. Dobby drafts with only a lift plan are covered too.
//! See `tests/wif/ATTRIBUTION.md` for sources.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::model::draft::DraftState;
use crate::model::wif::{Units, WifData};
use crate::wif_io::parser::{parse_wif, parse_wif_bytes};
use crate::wif_io::writer::write_wif;

const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/wif");

fn fixture_paths() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(FIXTURE_DIR)
        .unwrap_or_else(|e| panic!("cannot read {FIXTURE_DIR}: {e}"))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "wif").unwrap_or(false))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no fixtures found in {FIXTURE_DIR}");
    paths
}

/// Absolute path of a fixture in `tests/wif/`.
fn fixture(name: &str) -> PathBuf {
    Path::new(FIXTURE_DIR).join(name)
}

fn parse_file(path: &Path) -> anyhow::Result<WifData> {
    let content = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    parse_wif(&content)
}

/// Every fixture must parse without error.
#[test]
fn every_fixture_parses() {
    let mut failures = Vec::new();
    for path in fixture_paths() {
        if let Err(e) = parse_file(&path) {
            failures.push(format!("{}: {e:#}", path.file_name().unwrap().to_string_lossy()));
        }
    }
    assert!(
        failures.is_empty(),
        "{} fixture(s) failed to parse:\n  {}",
        failures.len(),
        failures.join("\n  ")
    );
}

/// The format's own reference example uses inline `;` comments on tie-up lines.
#[test]
fn spec_reference_example_parses() {
    let wif = parse_file(&fixture("twill-color-and-weave.wif"))
        .expect("spec reference example must parse");
    assert_eq!(wif.shafts, 4);
    assert_eq!(wif.treadles, 4);
    assert_eq!(wif.threading.len(), 8, "8 ends");
    // The inline comment must stay out of the parsed tie-up. Treadle 1 is {1,2}.
    assert_eq!(
        *wif.tieup.get(&1).expect("treadle 1"),
        [1, 2].into_iter().collect::<BTreeSet<usize>>(),
        "inline comment must be stripped from tie-up value"
    );
}

/// A dobby draft with only a lift plan. It has no tie-up or treadling, so the
/// picks come from LIFTPLAN.
#[test]
fn liftplan_only_dobby_draft() {
    let wif = parse_file(&fixture("dobby-liftplan.wif"))
        .expect("liftplan-only draft must parse");
    assert_eq!(wif.shafts, 8);

    let draft = DraftState::new(wif);
    assert_eq!(draft.num_picks(), 32, "32 picks from LIFTPLAN");
    // Pick 1 raises shafts 1, 5, 6 (LIFTPLAN line `1=1,5,6`).
    assert_eq!(
        draft.pattern[0],
        [1, 5, 6].into_iter().collect::<BTreeSet<usize>>()
    );
    // Pick 5 raises all 8 shafts (`5=1,2,3,4,5,6,7,8`).
    assert_eq!(draft.pattern[4], (1..=8).collect::<BTreeSet<usize>>());
}

/// A dobby draft with only a lift plan must survive a write → read round trip.
/// The writer must keep `[LIFTPLAN]` in the output.
#[test]
fn liftplan_only_round_trips() {
    let wif = parse_file(&fixture("dobby-liftplan.wif"))
        .expect("must parse");
    let written = write_wif(&wif);
    let wif2 = parse_wif(&written).expect("round-tripped dobby draft must parse");

    assert_eq!(wif2.shafts, wif.shafts);
    assert_eq!(wif2.liftplan, wif.liftplan, "lift plan must be preserved");

    let before = DraftState::new(wif);
    let after = DraftState::new(wif2);
    assert_eq!(after.num_picks(), before.num_picks(), "pick count preserved");
    assert_eq!(after.pattern, before.pattern, "raised-shaft pattern preserved");
}

/// A floor-loom draft (tie-up + treadling) must still round-trip unchanged.
#[test]
fn floor_loom_round_trips() {
    let wif = parse_file(&fixture("twill.wif")).expect("must parse");
    let wif2 = parse_wif(&write_wif(&wif)).expect("round-trip must parse");
    assert_eq!(wif2.tieup, wif.tieup);
    assert_eq!(wif2.treadling, wif.treadling);
    assert_eq!(wif2.threading, wif.threading);
    assert_eq!(
        DraftState::new(wif2).pattern,
        DraftState::new(wif).pattern
    );
}

/// `[TEXT] Title` / `Author` must be read.
#[test]
fn text_metadata_parsed() {
    let wif = parse_file(&fixture("houndstooth.wif")).expect("must parse");
    assert_eq!(wif.title.as_deref(), Some("Houndstooth (color-and-weave)"));
}

/// `[WARP COLORS]` / `[WEFT COLORS]` give a per-end / per-pick color index.
#[test]
fn per_thread_colors_parsed() {
    let wif = parse_file(&fixture("houndstooth.wif")).expect("must parse");
    assert_eq!(wif.warp_colors.len(), 32, "one color per end");
    assert_eq!(wif.weft_colors.len(), 32, "one color per pick");
    // Pattern is 1,1,1,1,2,2,2,2,... (color index).
    assert_eq!(wif.warp_colors[0], 1);
    assert_eq!(wif.warp_colors[4], 2);
    assert_eq!(wif.weft_colors[0], 1);
    assert_eq!(wif.weft_colors[4], 2);
}

/// Text and per-thread colors must survive a write → read round trip.
#[test]
fn colors_and_text_round_trip() {
    let wif = parse_file(&fixture("houndstooth.wif")).expect("must parse");
    let wif2 = parse_wif(&write_wif(&wif)).expect("round-trip must parse");
    assert_eq!(wif2.title, wif.title);
    assert_eq!(wif2.warp_colors, wif.warp_colors);
    assert_eq!(wif2.weft_colors, wif.weft_colors);
}

/// Sparse row sections. Missing ends and picks get the default, which is shaft
/// or treadle 0. The row length follows the declared `[WARP]`/`[WEFT] Threads`.
#[test]
fn sparse_sections_fill_defaults() {
    let src = "\
[WIF]
Version=1.1
Source Program=test
Date=today

[WEAVING]
Shafts=4
Treadles=4
Rising Shed=1

[WARP]
Threads=6
Color=1

[WEFT]
Threads=4
Color=2

[THREADING]
1=1
3=3
5=2

[TIEUP]
1=1,2

[TREADLING]
2=1
";
    let wif = parse_wif(src).expect("must parse");
    // 6 ends are declared. Only 1, 3 and 5 are threaded. The rest get shaft 0.
    assert_eq!(wif.threading, vec![1, 0, 3, 0, 2, 0]);
    // 4 picks are declared. Only pick 2 has a treadle pressed.
    let empty = BTreeSet::new();
    assert_eq!(wif.treadling, vec![empty.clone(), BTreeSet::from([1]), empty.clone(), empty]);
}

/// Spacing and thickness. Units and defaults parse, and so do sparse per-thread
/// overrides. All of them survive a write → read round trip. `Decipoints` stays
/// its own unit.
#[test]
fn spacing_thickness_round_trips() {
    let src = "\
[WIF]
Version=1.1
Source Program=test
Date=today

[WEAVING]
Shafts=4
Treadles=4
Rising Shed=1

[WARP]
Threads=4
Color=1
Units=Centimeters
Spacing=0.5
Thickness=0.2

[WEFT]
Threads=4
Color=2
Units=Decipoints
Spacing=0.4

[THREADING]
1=1
2=2
3=3
4=4

[TIEUP]
1=1,2

[TREADLING]
1=1
2=2
3=3
4=4

[WARP SPACING]
2=0.8

[WARP THICKNESS]
3=0.3
";
    let wif = parse_wif(src).expect("must parse");
    let m = &wif.metrics;
    assert_eq!(m.warp_units, Some(Units::Centimeters));
    assert_eq!(m.weft_units, Some(Units::Decipoints));
    assert_eq!(m.warp_spacing, Some(0.5));
    assert_eq!(m.warp_thickness, Some(0.2));
    assert_eq!(m.weft_spacing, Some(0.4));
    assert_eq!(m.weft_thickness, None);
    assert_eq!(m.warp_spacing_overrides, vec![(2, 0.8)]);
    assert_eq!(m.warp_thickness_overrides, vec![(3, 0.3)]);

    let wif2 = parse_wif(&write_wif(&wif)).expect("round-trip must parse");
    assert_eq!(wif2.metrics, wif.metrics, "metrics preserved across round-trip");
}

/// An ISO-8859-1 file that isn't valid UTF-8 must still parse. The Latin-1
/// fallback handles it.
#[test]
fn latin1_encoding_fallback() {
    // 0xE9 is 'é' in ISO-8859-1 but an invalid stand-alone UTF-8 byte.
    let mut bytes = Vec::new();
    bytes.extend_from_slice(
        b"[WIF]\nVersion=1.1\nSource Program=t\nDate=x\n\n\
          [WEAVING]\nShafts=2\nTreadles=2\nRising Shed=1\n\n\
          [WARP]\nThreads=2\n\n[WEFT]\nThreads=2\n\n\
          [THREADING]\n1=1\n2=2\n\n[TEXT]\nTitle=Caf",
    );
    bytes.push(0xE9); // é
    bytes.push(b'\n');
    assert!(std::str::from_utf8(&bytes).is_err(), "fixture is not valid UTF-8");

    let wif = parse_wif_bytes(&bytes).expect("Latin-1 file must parse");
    assert_eq!(wif.title.as_deref(), Some("Café"));
}

/// A floor-loom draft must also write a `[LIFTPLAN]` built from the tie-up.
/// The spec recommends this so programs that only read lift plans can use the
/// file.
#[test]
fn floor_loom_emits_derived_liftplan() {
    let wif = parse_file(&fixture("twill.wif")).expect("must parse");
    assert!(wif.rising_shed, "twill fixture is a rising shed");
    let written = write_wif(&wif);
    assert!(written.contains("[LIFTPLAN]"), "floor-loom output must include a lift plan");

    let wif2 = parse_wif(&written).expect("round-trip parse");
    // For a rising shed, the raised shafts are the raw tie-up rows. So the
    // built lift plan must match the pattern pick for pick.
    let pattern = DraftState::new(wif).pattern;
    assert_eq!(wif2.liftplan, pattern, "derived lift plan matches tie-up + treadling");
}

/// Duplicate keys must not crash the parser. The spec lets a reader keep the
/// first value or the last.
#[test]
fn duplicate_keys_do_not_crash() {
    let src = "\
[WIF]
Version=1.1
Source Program=test
Date=today

[WEAVING]
Shafts=4
Shafts=8
Treadles=4
Rising Shed=1

[WARP]
Threads=2

[WEFT]
Threads=2

[THREADING]
1=1
1=3
2=2
";
    let wif = parse_wif(src).expect("duplicate keys must not crash");
    // For now, scalar keys keep the first value. Indexed keys keep the last.
    assert_eq!(wif.shafts, 4);
    assert_eq!(wif.threading[0], 3);
}

/// `Rising Shed=false` must be read as a sinking shed.
#[test]
fn sinking_shed_detected() {
    let wif = parse_file(&fixture("sinking-shed-3-1.wif"))
        .expect("must parse");
    assert!(!wif.rising_shed, "Rising Shed=false means sinking shed");
}

/// Threading length must match the declared [WARP] Threads. This applies to
/// every fixture that parses and declares a thread count. It catches off-by-one
/// bugs in sparse or aligned sections.
#[test]
fn threading_length_matches_declared_threads() {
    for path in fixture_paths() {
        let Ok(wif) = parse_file(&path) else { continue };
        let content = std::fs::read_to_string(&path).unwrap();
        if let Some(declared) = declared_warp_threads(&content) {
            assert_eq!(
                wif.threading.len(),
                declared,
                "{}: threading length {} != declared WARP Threads {}",
                path.file_name().unwrap().to_string_lossy(),
                wif.threading.len(),
                declared
            );
        }
    }
}

fn declared_warp_threads(content: &str) -> Option<usize> {
    let mut in_warp = false;
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_warp = line.eq_ignore_ascii_case("[WARP]");
            continue;
        }
        if in_warp {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim().eq_ignore_ascii_case("Threads") {
                    return v.trim().parse().ok();
                }
            }
        }
    }
    None
}

/// Saving a file must keep its metadata. That means title and author, plus the
/// warp and weft sett (units, spacing and thickness). We check against the raw
/// keylines in each fixture. That way we also catch a value the parser drops,
/// which a plain round trip would miss.
#[test]
fn metadata_survives_save() {
    for path in fixture_paths() {
        let name = path.display().to_string();
        let before = parse_file(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let after = parse_wif(&write_wif(&before)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(before.title, after.title, "{name}: title");
        assert_eq!(before.author, after.author, "{name}: author");
        assert_eq!(before.metrics, after.metrics, "{name}: metrics");

        // Every Title / Spacing keyline in the file must have been read.
        let text = std::fs::read_to_string(&path).unwrap();
        let mut section = String::new();
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line.trim_matches(|c| c == '[' || c == ']').to_uppercase();
                continue;
            }
            let key = line.split('=').next().unwrap_or("").trim().to_lowercase();
            match (section.as_str(), key.as_str()) {
                ("TEXT", "title") => assert!(before.title.is_some(), "{name}: title not read"),
                ("WARP", "spacing") => {
                    assert!(before.metrics.warp_spacing.is_some(), "{name}: warp spacing not read")
                }
                ("WEFT", "spacing") => {
                    assert!(before.metrics.weft_spacing.is_some(), "{name}: weft spacing not read")
                }
                _ => {}
            }
        }
    }
}

/// Switching between tie-up/treadling and lift plan, either way and back,
/// must leave the woven pattern exactly as it was.
#[test]
fn switching_draft_form_keeps_the_pattern() {
    for path in fixture_paths() {
        let name = path.display().to_string();
        let mut d = DraftState::new(parse_file(&path).unwrap());
        let original = d.pattern.clone();
        let treadled = d.is_treadled();
        if treadled {
            d.convert_to_liftplan();
            assert!(!d.is_treadled(), "{name}");
            assert_eq!(d.pattern, original, "{name}: to lift plan");
        }
        let treadles = d.convert_to_tieup();
        assert!(d.is_treadled(), "{name}");
        assert_eq!(d.pattern, original, "{name}: to tie-up");
        assert!(treadles >= 1 && treadles <= d.num_picks(), "{name}: {treadles} treadles");
        // It must also survive a save in that form.
        let reread = DraftState::new(parse_wif(&write_wif(&d.wif)).unwrap());
        assert_eq!(reread.pattern, original, "{name}: saved");
    }
}


/// A minimal draft with only a lift plan. The caller supplies the
/// [WEAVING]/[WARP] head.
fn with_head(head: &str) -> String {
    format!("[WIF]\nVersion=1.1\n{head}\n[THREADING]\n1=1\n2=2\n[LIFTPLAN]\n1=1\n2=2\n")
}

/// Huge counts or keys give an error that names the field. The parser must
/// never try a giant allocation.
#[test]
fn oversized_counts_are_rejected() {
    let cases = [
        ("[WEAVING]\nShafts=4\nTreadles=4\n[WARP]\nThreads=4000000000\n", "[WARP] Threads"),
        ("[WEAVING]\nShafts=4\nTreadles=4\n[WEFT]\nThreads=100001\n", "[WEFT] Threads"),
        ("[WEAVING]\nShafts=100000\nTreadles=4\n", "Shafts"),
        ("[WEAVING]\nShafts=4\nTreadles=100000\n", "Treadles"),
    ];
    for (head, field) in cases {
        let err = parse_wif(&with_head(head)).expect_err(head).to_string();
        assert!(err.contains(field), "{head:?}: error {err:?} should name {field}");
    }
    let huge_key = "[WIF]\nVersion=1.1\n[WEAVING]\nShafts=4\nTreadles=4\n[THREADING]\n99999999999=1\n";
    let err = parse_wif(huge_key).expect_err("huge key").to_string();
    assert!(err.contains("[THREADING]"), "{err}");
    let overflow_key = "[WIF]\nVersion=1.1\n[WEAVING]\nShafts=4\nTreadles=4\n[THREADING]\n1=1\n[LIFTPLAN]\n999999999999999999999999=1\n";
    let err = parse_wif(overflow_key).expect_err("overflowing key").to_string();
    assert!(err.contains("[LIFTPLAN]"), "{err}");
}

/// Bad lines in [TIEUP] and [COLOR TABLE] are skipped, and parsing goes on.
#[test]
fn malformed_lines_are_skipped() {
    let src = "[WIF]\nVersion=1.1\n[WEAVING]\nShafts=4\nTreadles=2\n[THREADING]\n1=1\n2=x\n\
               [TIEUP]\n1=1,2\nfoo=3\n2=2,bar\n\
               [TREADLING]\n1=1\n2=2\n\
               [COLOR TABLE]\n1=255,0,0\n2=1.5,0,0\nx=1,2,3\n3=1,2\n";
    let wif = parse_wif(src).expect("lenient parse");
    assert_eq!(wif.threading, vec![1, 0]);
    assert_eq!(wif.tieup.len(), 1);
    assert_eq!(wif.tieup[&1], [1, 2].into_iter().collect());
    assert_eq!(wif.color_table.len(), 1);
    assert_eq!(wif.color_table[&1], (255, 0, 0));
}

/// Headers may have a trailing comment or spaces inside the brackets. Every
/// line-ending style (LF, CRLF, bare CR) works too.
#[test]
fn header_variants_and_line_endings() {
    let lf = "[WIF]\nVersion=1.1\n[ WEAVING ] ; loom setup\nShafts=4\nTreadles=2\n\
              [THREADING];ends\n1=1\n2=2\n[COLOR   TABLE]\n1=1,2,3\n[TIEUP]\n1=1\n[TREADLING]\n1=1\n";
    let base = parse_wif(lf).expect("LF");
    assert_eq!(base.shafts, 4);
    assert_eq!(base.threading, vec![1, 2]);
    assert_eq!(base.color_table[&1], (1, 2, 3));
    for (name, text) in [("CRLF", lf.replace('\n', "\r\n")), ("CR", lf.replace('\n', "\r"))] {
        assert_eq!(parse_wif(&text).expect(name), base, "{name} line endings");
    }
}

/// Drafts with only a lift plan may leave out `Treadles=`. It then defaults to
/// 0. With a tie-up or treadling, it defaults to the highest treadle used.
#[test]
fn missing_treadles_defaults() {
    let wif = parse_wif(&with_head("[WEAVING]\nShafts=2\n")).expect("no Treadles");
    assert_eq!(wif.treadles, 0);
    assert_eq!(wif.liftplan.len(), 2);

    let src = "[WIF]\nVersion=1.1\n[WEAVING]\nShafts=2\n[THREADING]\n1=1\n[TIEUP]\n1=1\n3=2\n[TREADLING]\n1=1\n2=3\n";
    assert_eq!(parse_wif(src).expect("derived Treadles").treadles, 3);
}

/// [TREADLING] without a tie-up gets written back. So does a [TIEUP] next to
/// a lift plan. Each one also gets its CONTENTS flag.
#[test]
fn partial_tieup_treadling_round_trips() {
    let treadling_only = "[WIF]\nVersion=1.1\n[WEAVING]\nShafts=2\nTreadles=2\n\
                          [THREADING]\n1=1\n2=2\n[TREADLING]\n1=1\n2=2\n3=1\n";
    let tieup_and_liftplan = "[WIF]\nVersion=1.1\n[WEAVING]\nShafts=2\nTreadles=2\n\
                              [THREADING]\n1=1\n2=2\n[TIEUP]\n1=1\n2=2\n[LIFTPLAN]\n1=1\n2=2,1\n";
    for src in [treadling_only, tieup_and_liftplan] {
        let wif = parse_wif(src).expect("parse");
        let out = write_wif(&wif);
        for (sec, present) in [
            ("TIEUP", !wif.tieup.is_empty()),
            ("TREADLING", !wif.treadling.is_empty()),
            ("LIFTPLAN", !wif.liftplan.is_empty()),
        ] {
            assert_eq!(out.contains(&format!("[{sec}]\n")), present, "[{sec}] section\n{out}");
            assert_eq!(out.contains(&format!("{sec}=true\n")), present, "{sec} CONTENTS flag\n{out}");
        }
        assert_eq!(parse_wif(&out).expect("re-parse"), wif, "round trip\n{out}");
    }
}

/// The writer stamps the crate version from Cargo.
#[test]
fn source_version_is_crate_version() {
    let out = write_wif(&WifData::new_default());
    assert!(out.contains(&format!("Source Version={}\n", env!("CARGO_PKG_VERSION"))));
}

/// Skeleton tie-ups press several treadles on one pick ("1=1,3"). Each pick
/// must keep all its treadles, weave the union of their tie-ups, and save the
/// same list again.
#[test]
fn multi_treadle_picks_are_kept() {
    let src = "\
[WIF]
Version=1.1
[WEAVING]
Shafts=4
Treadles=3
Rising Shed=true
[WARP]
Threads=4
[WEFT]
Threads=2
[THREADING]
1=1
2=2
3=3
4=4
[TIEUP]
1=1
2=2
3=3,4
[TREADLING]
1=1,3
2=2
";
    let wif = parse_wif(src).expect("must parse");
    assert_eq!(wif.treadling[0], BTreeSet::from([1, 3]));
    assert_eq!(wif.treadling[1], BTreeSet::from([2]));

    let draft = DraftState::new(wif.clone());
    assert_eq!(draft.pattern[0], BTreeSet::from([1, 3, 4]), "union of treadles 1 and 3");

    let written = write_wif(&wif);
    assert!(written.contains("[TREADLING]\n1=1,3\n2=2\n"), "{written}");
    assert_eq!(parse_wif(&written).expect("round trip").treadling, wif.treadling);
}

/// Return the raw key lines of one section of written WIF text, in order.
fn written_section(text: &str, name: &str) -> Vec<String> {
    let header = format!("[{name}]");
    text.lines()
        .skip_while(|l| *l != header)
        .skip(1)
        .take_while(|l| !l.is_empty() && !l.starts_with('['))
        .map(str::to_string)
        .collect()
}

/// Saving keeps [NOTES], extra [TEXT] keys, the [WIF] Date and sections we
/// don't use. Their order and spelling must stay the same.
#[test]
fn extra_metadata_survives_save() {
    let src = "\
[WIF]
Version=1.1
Date=March 3, 1999
Developers=wif@example.com
Source Program=Other Program
Source Version=2.0

[CONTENTS]
WEAVING=true
TEXT=true
NOTES=true
THREADING=true
Private Vendor Data=true

[TEXT]
Title=Test; with a semicolon
Address=1 Main St
EMail=weaver@example.com
Author=A. Weaver
Telephone=555-0100

[NOTES]
1=First note line
2=Second note line

[Private Vendor Data]
Zoom=3
Grid=on

[WEAVING]
Shafts=2
Treadles=2
Rising Shed=true

[WARP]
Threads=2

[WEFT]
Threads=2

[THREADING]
1=1
2=2

[TIEUP]
1=1
2=2

[TREADLING]
1=1
2=2

[YARN TABLE]
1=wool
";
    let pairs = |v: &[(&str, &str)]| -> Vec<(String, String)> {
        v.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    };
    let before = parse_wif(src).expect("must parse");
    assert_eq!(before.title.as_deref(), Some("Test; with a semicolon"));
    assert_eq!(
        before.text_extra,
        pairs(&[
            ("Address", "1 Main St"),
            ("EMail", "weaver@example.com"),
            ("Telephone", "555-0100"),
        ])
    );
    assert_eq!(
        before.wif_extra,
        pairs(&[("Date", "March 3, 1999"), ("Developers", "wif@example.com")])
    );
    assert_eq!(
        before.notes,
        pairs(&[("1", "First note line"), ("2", "Second note line")])
    );
    assert_eq!(
        before.extra_sections,
        vec![
            ("Private Vendor Data".to_string(), pairs(&[("Zoom", "3"), ("Grid", "on")])),
            ("YARN TABLE".to_string(), pairs(&[("1", "wool")])),
        ]
    );
    assert_eq!(before.extra_contents, pairs(&[("Private Vendor Data", "true")]));

    let written = write_wif(&before);
    let mut after = parse_wif(&written).expect("round trip");
    // A floor-loom draft gains a [LIFTPLAN] on save. Everything else must
    // come back the same.
    after.liftplan.clear();
    assert_eq!(before, after, "{written}");

    let contents = written_section(&written, "CONTENTS");
    for flag in ["TEXT=true", "NOTES=true", "Private Vendor Data=true"] {
        assert!(contents.iter().any(|l| l == flag), "missing {flag}:\n{written}");
    }
    assert_eq!(
        written_section(&written, "Private Vendor Data"),
        ["Zoom=3", "Grid=on"],
        "{written}"
    );
    // The writer still names itself as the source program.
    let header = written_section(&written, "WIF");
    assert!(header.iter().any(|l| l == "Source Program=Liftplan"), "{written}");
    assert!(header.iter().any(|l| l == "Date=March 3, 1999"), "{written}");
    assert!(!written.contains("Other Program"), "{written}");
}

/// Extra [TEXT] keys alone still get a [TEXT] section and a TEXT flag.
#[test]
fn text_extra_alone_sets_text_flag() {
    let mut wif = WifData::new_default();
    wif.text_extra = vec![("EMail".to_string(), "weaver@example.com".to_string())];
    let written = write_wif(&wif);
    assert!(written_section(&written, "CONTENTS").iter().any(|l| l == "TEXT=true"), "{written}");
    assert_eq!(written_section(&written, "TEXT"), ["EMail=weaver@example.com"], "{written}");
}

/// The editor pads the palette to 16 slots. A save must still write only the
/// colors the file had, when the padded slots keep their default colors.
#[test]
fn padded_palette_saves_only_used_colors() {
    let before = parse_file(&fixture("houndstooth.wif")).expect("must parse");
    assert_eq!(before.color_table.len(), 2);

    let draft = DraftState::new(before.clone());
    assert_eq!(draft.wif.color_table.len(), WifData::PALETTE_SIZE, "palette is padded");

    let written = write_wif(&draft.wif);
    assert_eq!(
        written_section(&written, "COLOR TABLE"),
        ["1=59,42,32", "2=230,242,239"],
        "{written}"
    );
    assert!(written_section(&written, "COLOR PALETTE").iter().any(|l| l == "Entries=2"), "{written}");
    assert_eq!(parse_wif(&written).expect("round trip").color_table, before.color_table);
}

/// A palette slot the user changed is saved, even when no thread uses it.
#[test]
fn edited_unused_palette_color_is_saved() {
    let mut draft = DraftState::new(parse_file(&fixture("houndstooth.wif")).expect("must parse"));
    draft.wif.set_palette_rgb(7, [1, 2, 3]);
    let written = write_wif(&draft.wif);
    assert_eq!(
        written_section(&written, "COLOR TABLE"),
        ["1=59,42,32", "2=230,242,239", "7=1,2,3"],
        "{written}"
    );
    assert!(written_section(&written, "COLOR PALETTE").iter().any(|l| l == "Entries=3"), "{written}");
}
