//! How strip layouts, layout templates and control surfaces are stored. The
//! page draws them; the desk reads them only to point what they name at
//! something else, as adding a desk file does.

use musli::{Decode, Encode};

use crate::{Color, is_default};

/// The version a strip's layout and a layout template are stored at.
pub const LAYOUT_VERSION: u32 = 1;

/// The version a control surface is stored at.
pub const SURFACE_VERSION: u32 = 2;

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
