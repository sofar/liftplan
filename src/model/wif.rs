// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::{BTreeSet, HashMap};

/// The most ends (warp threads) and picks (weft threads) we accept from a file.
/// This is far more than any real draft needs. It stops a broken or hostile
/// `Threads=` value or row key from making us allocate huge amounts of memory.
pub const MAX_THREADS: usize = 100_000;
/// The largest `Shafts=` value we accept from a file.
pub const MAX_SHAFTS: usize = 256;
/// The largest `Treadles=` value we accept from a file.
pub const MAX_TREADLES: usize = 256;

/// Measurement unit for spacing and thickness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Units {
    Inches,
    Centimeters,
    /// Old WIF unit. One decipoint is a tenth of a printer's point (1/720
    /// inch). We keep it as it is, so values load and save unchanged.
    Decipoints,
}

impl Units {
    /// The WIF keyword for this unit.
    pub fn as_str(self) -> &'static str {
        match self {
            Units::Inches => "Inches",
            Units::Centimeters => "Centimeters",
            Units::Decipoints => "Decipoints",
        }
    }
}

/// Warp and weft sett. Holds units, default spacing and thickness, and sparse
/// per-thread overrides. Every field is optional. A draft with no metrics
/// leaves them all empty.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ThreadMetrics {
    pub warp_units: Option<Units>,
    pub weft_units: Option<Units>,
    pub warp_spacing: Option<f32>,
    pub weft_spacing: Option<f32>,
    pub warp_thickness: Option<f32>,
    pub weft_thickness: Option<f32>,
    /// Sparse per-end spacing overrides (1-based end index, value in units).
    pub warp_spacing_overrides: Vec<(usize, f32)>,
    /// Sparse per-pick spacing overrides.
    pub weft_spacing_overrides: Vec<(usize, f32)>,
    /// Sparse per-end thickness overrides.
    pub warp_thickness_overrides: Vec<(usize, f32)>,
    /// Sparse per-pick thickness overrides.
    pub weft_thickness_overrides: Vec<(usize, f32)>,
}

impl ThreadMetrics {
    /// True when the draft has any warp metric to write.
    pub fn has_warp(&self) -> bool {
        self.warp_units.is_some()
            || self.warp_spacing.is_some()
            || self.warp_thickness.is_some()
            || !self.warp_spacing_overrides.is_empty()
            || !self.warp_thickness_overrides.is_empty()
    }

    /// True when the draft has any weft metric to write.
    pub fn has_weft(&self) -> bool {
        self.weft_units.is_some()
            || self.weft_spacing.is_some()
            || self.weft_thickness.is_some()
            || !self.weft_spacing_overrides.is_empty()
            || !self.weft_thickness_overrides.is_empty()
    }
}

/// The contents of a WIF (Weaving Information File), field for field.
#[derive(Debug, Clone, PartialEq)]
pub struct WifData {
    pub shafts: usize,
    pub treadles: usize,
    pub rising_shed: bool,
    /// thread index -> shaft (1-based shafts)
    pub threading: Vec<usize>,
    /// treadle -> set of shafts (1-based)
    pub tieup: HashMap<usize, BTreeSet<usize>>,
    /// The treadles pressed on each pick. A pick can press more than one
    /// treadle, as with a skeleton tie-up. An empty set means no treadle.
    pub treadling: Vec<BTreeSet<usize>>,
    /// pick index -> set of shafts raised (1-based). This is empty when the
    /// draft uses a tie-up and treadling instead of a lift plan.
    pub liftplan: Vec<BTreeSet<usize>>,
    /// color index -> (r, g, b) raw values
    pub color_table: HashMap<usize, (u16, u16, u16)>,
    /// max value in palette range (for example 999)
    pub palette_range: u16,
    /// warp color index into color_table (default for ends without an override)
    pub warp_color_idx: usize,
    /// weft color index into color_table (default for picks without an override)
    pub weft_color_idx: usize,
    /// per-end color index (length = number of ends). Defaults to warp_color_idx.
    pub warp_colors: Vec<usize>,
    /// per-pick color index (length = number of picks). Defaults to weft_color_idx.
    pub weft_colors: Vec<usize>,
    /// [TEXT] Title, if present
    pub title: Option<String>,
    /// [TEXT] Author, if present
    pub author: Option<String>,
    /// Other [TEXT] keys, such as Address or EMail. They are kept in file
    /// order with the key spelling from the file.
    pub text_extra: Vec<(String, String)>,
    /// [WIF] keys that the writer doesn't make itself, such as Date. The
    /// writer always writes its own Version, Source Program and Source
    /// Version.
    pub wif_extra: Vec<(String, String)>,
    /// The [NOTES] section as key and value pairs, in file order.
    pub notes: Vec<(String, String)>,
    /// Sections the parser doesn't use, such as "PRIVATE ..." sections. Each
    /// has its name as spelled in the file and its key lines in file order.
    /// They are written back after the known sections.
    pub extra_sections: Vec<(String, Vec<(String, String)>)>,
    /// [CONTENTS] lines that name one of the `extra_sections`. They are
    /// written back as they were.
    pub extra_contents: Vec<(String, String)>,
    /// Warp and weft sett, with units, spacing, thickness and per-thread
    /// overrides.
    pub metrics: ThreadMetrics,
}

impl WifData {
    pub fn new_default() -> Self {
        // Plain weave. Two shafts are threaded 1,2,1,2 with a straight tie-up.
        // The two treadles take turns raising the odd and even shafts.
        let mut tieup = HashMap::new();
        tieup.insert(1, [1].into_iter().collect());
        tieup.insert(2, [2].into_iter().collect());

        let threading: Vec<usize> = (0..20).map(|i| (i % 2) + 1).collect();
        let treadling: Vec<BTreeSet<usize>> =
            (0..20).map(|i| BTreeSet::from([(i % 2) + 1])).collect();

        let mut color_table = HashMap::new();
        color_table.insert(1, (255, 255, 255));
        color_table.insert(2, (0, 0, 0));

        WifData {
            shafts: 2,
            treadles: 2,
            rising_shed: true,
            threading,
            tieup,
            treadling,
            liftplan: Vec::new(),
            color_table,
            palette_range: 255,
            warp_color_idx: 1,
            weft_color_idx: 2,
            warp_colors: vec![1; 20],
            weft_colors: vec![2; 20],
            title: None,
            author: None,
            text_extra: Vec::new(),
            wif_extra: Vec::new(),
            notes: Vec::new(),
            extra_sections: Vec::new(),
            extra_contents: Vec::new(),
            metrics: ThreadMetrics::default(),
        }
    }

    /// How many palette slots the editor lets you set. This is enough for
    /// almost any hand-woven draft. Files with more colors still load. The
    /// swatch grid shows only the first [`PALETTE_SIZE`].
    pub const PALETTE_SIZE: usize = 16;

    /// A default 16-color palette (8-bit RGB). It fills empty palette slots.
    /// It never overwrites colors from a loaded file.
    const DEFAULT_PALETTE: [(u8, u8, u8); 16] = [
        (255, 255, 255), // 1  white
        (0, 0, 0),       // 2  black
        (200, 40, 40),   // 3  red
        (40, 160, 60),   // 4  green
        (40, 80, 200),   // 5  blue
        (230, 200, 40),  // 6  yellow
        (40, 180, 200),  // 7  cyan
        (200, 60, 180),  // 8  magenta
        (230, 130, 40),  // 9  orange
        (120, 60, 180),  // 10 purple
        (140, 90, 50),   // 11 brown
        (230, 150, 180), // 12 pink
        (130, 130, 130), // 13 gray
        (30, 100, 70),   // 14 teal
        (30, 40, 90),    // 15 navy
        (90, 90, 40),    // 16 olive
    ];

    /// Convert a raw palette triple (in `palette_range` scale) to 8-bit.
    fn to_u8(&self, v: u16) -> u8 {
        let max = self.palette_range.max(1) as f32;
        (v as f32 * 255.0 / max).round().clamp(0.0, 255.0) as u8
    }

    /// Convert an 8-bit channel to this file's `palette_range` scale.
    fn scale_channel(&self, v: u8) -> u16 {
        let max = self.palette_range.max(1) as f32;
        (v as f32 * max / 255.0).round() as u16
    }

    /// Fill any missing palette slots 1..=[`PALETTE_SIZE`] with defaults. Then
    /// the editor always has a full 16-color palette to show. Colors from the
    /// file stay as they are.
    pub fn ensure_palette(&mut self) {
        for idx in 1..=Self::DEFAULT_PALETTE.len() {
            if !self.color_table.contains_key(&idx) {
                if let Some(raw) = self.default_palette_raw(idx) {
                    self.color_table.insert(idx, raw);
                }
            }
        }
    }

    /// The default color for a palette slot, in this file's `palette_range`
    /// scale. Slots past the default palette have no default and give `None`.
    pub fn default_palette_raw(&self, idx: usize) -> Option<(u16, u16, u16)> {
        let &(r, g, b) = Self::DEFAULT_PALETTE.get(idx.checked_sub(1)?)?;
        Some((self.scale_channel(r), self.scale_channel(g), self.scale_channel(b)))
    }

    /// The 8-bit color of a palette slot, for display in a swatch.
    pub fn palette_rgb(&self, idx: usize) -> [u8; 3] {
        let (r, g, b) = self.color_table.get(&idx).copied().unwrap_or((128, 128, 128));
        [self.to_u8(r), self.to_u8(g), self.to_u8(b)]
    }

    /// Reprogram a palette slot from an 8-bit color (from a color picker).
    pub fn set_palette_rgb(&mut self, idx: usize, rgb: [u8; 3]) {
        self.color_table.insert(
            idx,
            (self.scale_channel(rgb[0]), self.scale_channel(rgb[1]), self.scale_channel(rgb[2])),
        );
    }

    /// Scale a raw color value to the 0-255 range. It rounds the same way as
    /// [`Self::palette_rgb`].
    pub fn normalize_color(&self, idx: usize) -> egui::Color32 {
        let [r, g, b] = self.palette_rgb(idx);
        egui::Color32::from_rgb(r, g, b)
    }

    pub fn warp_color(&self) -> egui::Color32 {
        self.normalize_color(self.warp_color_idx)
    }

    pub fn weft_color(&self) -> egui::Color32 {
        self.normalize_color(self.weft_color_idx)
    }
}
