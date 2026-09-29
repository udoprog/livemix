//! How strip layouts, layout templates, control surfaces and mixers are
//! stored. The page draws them; the desk reads them only to point what they
//! name at something else, as adding a desk file does.

use std::collections::BTreeMap;

use musli::{Decode, Encode};

use crate::{Color, is_default};

/// The version a strip's layout and a layout template are stored at.
pub const LAYOUT_VERSION: u32 = 1;

/// The version a control surface is stored at.
pub const SURFACE_VERSION: u32 = 2;

/// The version a mixer is stored at.
pub const MIX_VERSION: u32 = 4;

/// How many columns a surface has until somebody says otherwise.
pub const SURFACE_COLUMNS: usize = 8;

/// How many rows a surface reads in until somebody says otherwise.
pub const SURFACE_ROWS: usize = 4;

/// One strip's layout, as its keyed row holds it.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct StoredLayout {
    pub version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    pub template: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    pub rows: Vec<StoredRow>,
}

/// One template, as its own global row holds it.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct StoredTemplate {
    pub version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    pub name: String,
    #[musli(default, skip_encoding_if = is_default)]
    pub rows: Vec<StoredRow>,
}

/// A cell holding nothing is written as the empty name, so a row keeps its
/// shape: the columns either side of a gap are where somebody put them.
#[derive(Debug, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct StoredRow {
    #[musli(default, skip_encoding_if = is_default)]
    pub cells: Vec<String>,
}

/// One surface, as it is stored.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct StoredSurface {
    pub version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    pub name: String,
    #[musli(default, skip_encoding_if = is_default)]
    pub color: Color,
    #[musli(default = default_columns, skip_encoding_if = is_default_columns)]
    pub columns: usize,
    #[musli(default = default_rows, skip_encoding_if = is_default_rows)]
    pub rows: usize,
    #[musli(default, skip_encoding_if = is_default)]
    pub cells: Vec<StoredCell>,
}

/// One cell of a surface: the control it holds, as its address reads, and
/// where it stands.
#[derive(Debug, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct StoredCell {
    pub address: String,
    #[musli(default, skip_encoding_if = is_default)]
    pub col: usize,
    #[musli(default, skip_encoding_if = is_default)]
    pub row: usize,
    #[musli(default = one, skip_encoding_if = is_one)]
    pub w: usize,
    #[musli(default = one, skip_encoding_if = is_one)]
    pub h: usize,
    #[musli(default, skip_encoding_if = is_default)]
    pub widget: Option<String>,
}

/// One mixer, as its session row holds it. Strips are named by the tokens
/// `in:N`, `out:N`, `bus:N` and `dca:N`, with the identifier in decimal; what
/// the inputs section is given over to is one of those, a DCA or a bus alone,
/// or a strip after `<` (what feeds it) or `>` (where it sends).
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct StoredMix {
    pub version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    pub name: String,
    #[musli(default, skip_encoding_if = is_default)]
    pub color: Color,
    #[musli(default = shown, skip_encoding_if = is_shown)]
    pub show_inputs: bool,
    #[musli(default = shown, skip_encoding_if = is_shown)]
    pub show_outputs: bool,
    #[musli(default = shown, skip_encoding_if = is_shown)]
    pub show_buses: bool,
    #[musli(default = shown, skip_encoding_if = is_shown)]
    pub show_dcas: bool,
    #[musli(default, skip_encoding_if = is_default)]
    pub page_size: usize,
    #[musli(default, skip_encoding_if = is_default)]
    pub hidden: Vec<String>,
    #[musli(default, skip_encoding_if = is_default)]
    pub feeding: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    pub pages: BTreeMap<String, usize>,
    #[musli(default = shown, skip_encoding_if = is_shown)]
    pub show_all_routes: bool,
    #[musli(default = shown, skip_encoding_if = is_shown)]
    pub show_config: bool,
}

/// A mixer shows what a payload says nothing about.
fn shown() -> bool {
    true
}

fn is_shown(value: &bool) -> bool {
    *value
}

fn default_columns() -> usize {
    SURFACE_COLUMNS
}

fn is_default_columns(columns: &usize) -> bool {
    *columns == SURFACE_COLUMNS
}

fn default_rows() -> usize {
    SURFACE_ROWS
}

fn is_default_rows(rows: &usize) -> bool {
    *rows == SURFACE_ROWS
}

fn one() -> usize {
    1
}

fn is_one(value: &usize) -> bool {
    *value == 1
}
