//! Parser for Ableton Live Set (.als) metadata.
//!
//! An `.als` file is a gzip stream wrapping UTF-8 XML. This crate inflates the
//! stream and scans the XML for the two fields the Explorer property handler
//! exposes: the set BPM (`<Tempo><Manual Value="…"/>`) and the user track names
//! (`<Tracks>…/Name/EffectiveName@Value`).
//!
//! Phase 0 stub: returns placeholder values until the scanner lands.

/// Metadata extracted from a Live Set.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AlsMeta {
    /// Set tempo in BPM, if found.
    pub bpm: Option<f64>,
    /// Track names in document order.
    pub track_names: Vec<String>,
}

/// Phase 0 placeholder used by the spike handler.
pub fn stub_meta() -> AlsMeta {
    AlsMeta {
        bpm: Some(128.0),
        track_names: vec!["Drums".into(), "Bass".into(), "Lead".into()],
    }
}
