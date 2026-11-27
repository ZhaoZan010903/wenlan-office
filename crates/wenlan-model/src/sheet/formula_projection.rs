use super::AxisPin;

/// Original formula text and its versioned token bindings. Current A1 notation
/// may differ after sheet renaming or structural edits. It is the value of the
/// worksheet cell at the revision that produced the projection.
#[derive(Clone, Debug, PartialEq)]
pub struct FormulaProjection {
    pub source: String,
    pub current_source: String,
    pub syntax_version: u32,
    pub bindings: Vec<u8>,
    pub pins: Vec<AxisPin>,
}
