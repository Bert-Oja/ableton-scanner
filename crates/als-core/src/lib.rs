//! Parser for Ableton Live Set (.als) metadata.
//!
//! An `.als` file is a gzip stream wrapping UTF-8 XML. This crate inflates the
//! stream and scans the XML for two fields:
//!
//! * the set BPM — `<Tempo><Manual Value="…"/>` inside the main track's mixer
//!   (`LiveSet/MainTrack/DeviceChain/Mixer` in Live 12,
//!   `LiveSet/MasterTrack/DeviceChain/Mixer` in Live 11 and earlier);
//! * the user track names — direct children of `LiveSet/Tracks` that are
//!   `AudioTrack`, `MidiTrack` or `GroupTrack` (return tracks are excluded),
//!   each with a `Name/EffectiveName@Value` (falling back to `Name/UserName@Value`).
//!
//! The scan is a single pass over the XML bytes with a small element-name
//! stack; no DOM is built. Malformed input yields empty metadata — the parser
//! never panics and never writes anything.

use std::io::Read;

use flate2::read::GzDecoder;

/// Upper bound on the decompressed XML we are willing to scan (guards against
/// decompression bombs). Real sets are 1–30 MB; 64 MiB is generous headroom.
pub const MAX_XML_BYTES: usize = 64 * 1024 * 1024;

/// Metadata extracted from a Live Set.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AlsMeta {
    /// Set tempo in BPM, if found.
    pub bpm: Option<f64>,
    /// Track names in document order (empty names are skipped).
    pub track_names: Vec<String>,
}

/// Parse `.als` bytes (gzip-compressed XML; plain XML is accepted too, as very
/// old Live versions wrote uncompressed sets). Never fails — returns empty
/// metadata for anything it cannot make sense of.
pub fn parse_als(data: &[u8]) -> AlsMeta {
    if data.is_empty() {
        return AlsMeta::default();
    }
    if data.len() >= 2 && data[0] == 0x1f && data[1] == 0x8b {
        match inflate(data) {
            Some(xml) => scan_xml(&xml),
            None => AlsMeta::default(),
        }
    } else if looks_like_xml(data) {
        scan_xml(data)
    } else {
        AlsMeta::default()
    }
}

fn inflate(data: &[u8]) -> Option<Vec<u8>> {
    let mut xml = Vec::new();
    let mut dec = GzDecoder::new(data).take(MAX_XML_BYTES as u64 + 1);
    dec.read_to_end(&mut xml).ok()?;
    if xml.len() > MAX_XML_BYTES {
        return None;
    }
    Some(xml)
}

fn looks_like_xml(data: &[u8]) -> bool {
    let mut s = data;
    if s.starts_with(&[0xEF, 0xBB, 0xBF]) {
        s = &s[3..];
    }
    while let Some((first, rest)) = s.split_first() {
        if first.is_ascii_whitespace() {
            s = rest;
        } else {
            break;
        }
    }
    s.first() == Some(&b'<')
}

// ---------------------------------------------------------------------------
// XML scan
// ---------------------------------------------------------------------------

struct TrackAccum<'a> {
    /// Stack length while inside the track element.
    depth: usize,
    tag: &'a [u8],
    effective: Option<String>,
    user: Option<String>,
}

fn is_track_tag(name: &[u8]) -> bool {
    // ReturnTrack is deliberately excluded: only the visible track list.
    matches!(name, b"AudioTrack" | b"MidiTrack" | b"GroupTrack")
}

fn is_clip_or_scene_tag(name: &[u8]) -> bool {
    matches!(
        name,
        b"Scene" | b"Scenes" | b"MidiClip" | b"AudioClip" | b"Clip" | b"ArrangerClip"
    )
}

fn scan_xml(xml: &[u8]) -> AlsMeta {
    let mut meta = AlsMeta::default();
    let mut fallback_bpm: Option<f64> = None;
    let mut stack: Vec<&[u8]> = Vec::new();
    let mut track: Option<TrackAccum> = None;

    let n = xml.len();
    let mut i = 0usize;
    while i < n {
        let lt = match find_byte(xml, i, b'<') {
            Some(p) => p,
            None => break,
        };

        // Skip non-element constructs.
        if xml[lt..].starts_with(b"<!--") {
            match find_sub(xml, lt + 4, b"-->") {
                Some(p) => {
                    i = p + 3;
                    continue;
                }
                None => break,
            }
        }
        if xml[lt..].starts_with(b"<![CDATA[") {
            match find_sub(xml, lt + 9, b"]]>") {
                Some(p) => {
                    i = p + 3;
                    continue;
                }
                None => break,
            }
        }
        if xml[lt..].starts_with(b"<?") {
            match find_sub(xml, lt + 2, b"?>") {
                Some(p) => {
                    i = p + 2;
                    continue;
                }
                None => break,
            }
        }
        if xml[lt..].starts_with(b"<!") {
            match find_byte(xml, lt + 2, b'>') {
                Some(p) => {
                    i = p + 1;
                    continue;
                }
                None => break,
            }
        }

        let gt = match find_tag_end(xml, lt) {
            Some(p) => p,
            None => break,
        };
        let tag = &xml[lt + 1..gt];
        i = gt + 1;
        if tag.is_empty() {
            continue;
        }

        if tag[0] == b'/' {
            // Closing tag.
            on_end(&mut stack, &mut track, &mut meta);
            continue;
        }

        let self_closing = tag.last() == Some(&b'/');
        let inner = if self_closing {
            &tag[..tag.len() - 1]
        } else {
            tag
        };
        let name = element_name(inner);
        if name.is_empty() {
            continue;
        }

        stack.push(name);
        on_start(
            name,
            inner,
            &stack,
            &mut meta,
            &mut fallback_bpm,
            &mut track,
        );
        if self_closing {
            on_end(&mut stack, &mut track, &mut meta);
        }
    }

    if meta.bpm.is_none() {
        meta.bpm = fallback_bpm;
    }
    meta
}

fn on_start<'a>(
    name: &'a [u8],
    inner: &[u8],
    stack: &[&'a [u8]],
    meta: &mut AlsMeta,
    fallback_bpm: &mut Option<f64>,
    track: &mut Option<TrackAccum<'a>>,
) {
    let depth = stack.len();
    let parent: &[u8] = if depth >= 2 { stack[depth - 2] } else { b"" };

    // --- tempo: .../DeviceChain/Mixer/Tempo/Manual ---
    if name == b"Manual" && parent == b"Tempo" {
        if let Some(v) = get_attr(inner, b"Value") {
            if let Some(bpm) = parse_f64(v) {
                // Primary: the main track's mixer tempo.
                let is_main = depth >= 6
                    && stack[depth - 3] == b"Mixer"
                    && stack[depth - 4] == b"DeviceChain"
                    && (stack[depth - 5] == b"MainTrack" || stack[depth - 5] == b"MasterTrack");
                if is_main {
                    if meta.bpm.is_none() {
                        meta.bpm = Some(bpm);
                    }
                } else if !stack.iter().any(|s| is_clip_or_scene_tag(s)) {
                    // Tolerant fallback for unexpected layouts.
                    if fallback_bpm.is_none() {
                        *fallback_bpm = Some(bpm);
                    }
                }
            }
        }
    }

    // --- track element: direct child of LiveSet/Tracks ---
    if depth >= 4
        && is_track_tag(name)
        && parent == b"Tracks"
        && stack[depth - 3] == b"LiveSet"
    {
        *track = Some(TrackAccum {
            depth,
            tag: name,
            effective: None,
            user: None,
        });
        return;
    }

    // --- track name: track/Name/EffectiveName or track/Name/UserName ---
    if let Some(t) = track.as_ref() {
        if depth == t.depth + 2
            && parent == b"Name"
            && stack[depth - 3] == t.tag
            && (name == b"EffectiveName" || name == b"UserName")
        {
            if let Some(v) = get_attr(inner, b"Value") {
                let s = unescape(&String::from_utf8_lossy(v));
                let t = track.as_mut().unwrap();
                if name == b"EffectiveName" {
                    t.effective = Some(s);
                } else {
                    t.user = Some(s);
                }
            }
        }
    }
}

fn on_end(stack: &mut Vec<&[u8]>, track: &mut Option<TrackAccum>, meta: &mut AlsMeta) {
    stack.pop();
    let finished = match track.as_ref() {
        Some(t) => stack.len() < t.depth,
        None => false,
    };
    if finished {
        let t = track.take().unwrap();
        let name = match t.effective {
            Some(e) if !e.is_empty() => e,
            _ => t.user.unwrap_or_default(),
        };
        if !name.is_empty() {
            meta.track_names.push(name);
        }
    }
}

// ---------------------------------------------------------------------------
// Low-level helpers
// ---------------------------------------------------------------------------

fn find_byte(data: &[u8], from: usize, needle: u8) -> Option<usize> {
    data[from..].iter().position(|&b| b == needle).map(|p| from + p)
}

fn find_sub(data: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || from >= data.len() {
        return None;
    }
    let last = data.len().checked_sub(needle.len())?;
    if from > last {
        return None;
    }
    let first = needle[0];
    let mut i = from;
    while i <= last {
        match find_byte(&data[..=last + needle.len() - 1], i, first) {
            Some(p) if p <= last => {
                if &data[p..p + needle.len()] == needle {
                    return Some(p);
                }
                i = p + 1;
            }
            _ => return None,
        }
    }
    None
}

/// Find the `>` that closes a tag starting at `lt`, ignoring `>` inside quotes.
fn find_tag_end(xml: &[u8], lt: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    let mut i = lt + 1;
    while i < xml.len() {
        let b = xml[i];
        match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
            }
            None => {
                if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b'>' {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}

/// Element name: leading bytes up to whitespace or `/`.
fn element_name(inner: &[u8]) -> &[u8] {
    let mut i = 0;
    while i < inner.len() && inner[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    while i < inner.len() && !inner[i].is_ascii_whitespace() && inner[i] != b'/' {
        i += 1;
    }
    &inner[start..i]
}

/// Value of attribute `name` inside a start tag body (between the element name
/// and the closing `>`).
fn get_attr<'a>(inner: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let mut i = 0;
    // Skip the element name.
    while i < inner.len() && !inner[i].is_ascii_whitespace() {
        i += 1;
    }
    while i < inner.len() {
        while i < inner.len() && inner[i].is_ascii_whitespace() {
            i += 1;
        }
        let kstart = i;
        while i < inner.len() && inner[i] != b'=' && !inner[i].is_ascii_whitespace() {
            i += 1;
        }
        let key = &inner[kstart..i];
        while i < inner.len() && inner[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= inner.len() || inner[i] != b'=' {
            continue;
        }
        i += 1;
        while i < inner.len() && inner[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= inner.len() {
            break;
        }
        let q = inner[i];
        if q != b'"' && q != b'\'' {
            // Unquoted value: read to whitespace.
            let vstart = i;
            while i < inner.len() && !inner[i].is_ascii_whitespace() {
                i += 1;
            }
            if key == name {
                return Some(&inner[vstart..i]);
            }
            continue;
        }
        i += 1;
        let vstart = i;
        while i < inner.len() && inner[i] != q {
            i += 1;
        }
        let value = &inner[vstart..i];
        if i < inner.len() {
            i += 1; // closing quote
        }
        if key == name {
            return Some(value);
        }
    }
    None
}

fn parse_f64(v: &[u8]) -> Option<f64> {
    let s = std::str::from_utf8(v).ok()?.trim();
    let n: f64 = s.parse().ok()?;
    if n.is_finite() {
        Some(n)
    } else {
        None
    }
}

/// Decode the five predefined XML entities and numeric character references.
fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with('&') {
            if let Some(semi) = rest.find(';') {
                let ent = &rest[1..semi];
                let replacement: Option<char> = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                        u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                    }
                    _ if ent.starts_with('#') => {
                        ent[1..].parse::<u32>().ok().and_then(char::from_u32)
                    }
                    _ => None,
                };
                if let Some(c) = replacement {
                    out.push(c);
                    i += semi + 1;
                    continue;
                }
            }
            out.push('&');
            i += 1;
        } else {
            let ch = rest.chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn gz(xml: &str) -> Vec<u8> {
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(xml.as_bytes()).unwrap();
        enc.finish().unwrap()
    }

    /// Live 12-shaped document: MainTrack tempo, scenes with their own Tempo
    /// element, audio/midi/group/return track tags, entities, self-closing tags.
    fn live12_xml() -> String {
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5" MinorVersion="12.0_12120" Creator="Ableton Live 12.1.10">
 <LiveSet>
  <NextPointeeId Value="38088" />
  <Tracks>
   <MidiTrack Id="30">
    <Name><EffectiveName Value="Sample" /><UserName Value="Sample" /></Name>
    <DeviceChain><MidiToAudioDeviceChain /></DeviceChain>
   </MidiTrack>
   <AudioTrack Id="37">
    <Name><EffectiveName Value="Bass &amp; Drums" /><UserName Value="" /></Name>
   </AudioTrack>
   <GroupTrack Id="12">
    <Name><EffectiveName Value="Group &lt;A&gt;" /><UserName Value="grp" /></Name>
   </GroupTrack>
   <ReturnTrack Id="33">
    <Name><EffectiveName Value="A-Reverb" /><UserName Value="Reverb" /></Name>
   </ReturnTrack>
  </Tracks>
  <MainTrack Id="0">
   <DeviceChain>
    <Mixer>
     <Tempo>
      <LomId Value="0" />
      <Manual Value="73" />
      <MidiControllerRange><Min Value="60" /><Max Value="200" /></MidiControllerRange>
     </Tempo>
    </Mixer>
   </DeviceChain>
  </MainTrack>
  <Scenes>
   <Scene Id="1"><Name Value="Scene 1" /><Tempo><Manual Value="999" /></Tempo></Scene>
   <Scene Id="2"><Name Value="Scene 2" /><Tempo><LomId Value="0" /></Tempo></Scene>
  </Scenes>
 </LiveSet>
</Ableton>"#
            .to_string()
    }

    #[test]
    fn live12_gzip_full() {
        let meta = parse_als(&gz(&live12_xml()));
        assert_eq!(meta.bpm, Some(73.0));
        assert_eq!(meta.track_names, vec!["Sample", "Bass & Drums", "Group <A>"]);
    }

    #[test]
    fn live12_plain_xml_is_accepted() {
        let meta = parse_als(live12_xml().as_bytes());
        assert_eq!(meta.bpm, Some(73.0));
        assert_eq!(meta.track_names.len(), 3);
    }

    #[test]
    fn return_tracks_are_excluded() {
        let xml = r#"<Ableton><LiveSet><Tracks>
   <MidiTrack Id="1"><Name><EffectiveName Value="A" /></Name></MidiTrack>
   <ReturnTrack Id="2"><Name><EffectiveName Value="Reverb Return" /></Name></ReturnTrack>
   <AudioTrack Id="3"><Name><EffectiveName Value="B" /></Name></AudioTrack>
  </Tracks></LiveSet></Ableton>"#;
        let meta = parse_als(&gz(xml));
        assert_eq!(meta.track_names, vec!["A", "B"]);
    }

    #[test]
    fn live11_mastertrack() {
        let xml = r#"<Ableton MajorVersion="5" MinorVersion="11.0_11300">
 <LiveSet>
  <Tracks>
   <AudioTrack Id="1"><Name><EffectiveName Value="Kick" /><UserName Value="Kick" /></Name></AudioTrack>
  </Tracks>
  <MasterTrack Id="0"><DeviceChain><Mixer>
   <Tempo><Manual Value="124.5" /></Tempo>
  </Mixer></DeviceChain></MasterTrack>
 </LiveSet>
</Ableton>"#;
        let meta = parse_als(&gz(xml));
        assert_eq!(meta.bpm, Some(124.5));
        assert_eq!(meta.track_names, vec!["Kick"]);
    }

    #[test]
    fn user_name_used_when_effective_name_missing_or_empty() {
        let xml = r#"<Ableton><LiveSet><Tracks>
   <MidiTrack Id="1"><Name><UserName Value="Lead" /></Name></MidiTrack>
   <MidiTrack Id="2"><Name><EffectiveName Value="" /><UserName Value="Pad" /></Name></MidiTrack>
   <MidiTrack Id="3"><Name><EffectiveName Value="Keys" /><UserName Value="ignored" /></Name></MidiTrack>
   <MidiTrack Id="4"><Name /></MidiTrack>
  </Tracks></LiveSet></Ableton>"#;
        let meta = parse_als(gz(xml).as_slice());
        assert_eq!(meta.track_names, vec!["Lead", "Pad", "Keys"]);
        assert_eq!(meta.bpm, None);
    }

    #[test]
    fn fallback_tempo_when_layout_is_unexpected() {
        let xml = r#"<Ableton><LiveSet><Tracks>
   <MidiTrack Id="1"><Name><EffectiveName Value="X" /></Name></MidiTrack>
  </Tracks>
  <Something><Tempo><Manual Value="140" /></Tempo></Something>
  <Scenes><Scene><Tempo><Manual Value="111" /></Tempo></Scene></Scenes>
 </LiveSet></Ableton>"#;
        let meta = parse_als(&gz(xml));
        assert_eq!(meta.bpm, Some(140.0));
    }

    #[test]
    fn clip_tempo_is_not_mistaken_for_set_tempo() {
        let xml = r#"<Ableton><LiveSet><Tracks>
   <MidiTrack Id="1"><Name><EffectiveName Value="X" /></Name>
    <ClipSlot><MidiClip Id="2"><Tempo><Manual Value="95" /></Tempo></MidiClip></ClipSlot>
   </MidiTrack>
  </Tracks></LiveSet></Ableton>"#;
        let meta = parse_als(&gz(xml));
        assert_eq!(meta.bpm, None);
    }

    #[test]
    fn tracks_outside_liveset_are_ignored() {
        let xml = r#"<Ableton><LiveSet><Tracks>
   <MidiTrack Id="1"><Name><EffectiveName Value="Real" /></Name></MidiTrack>
  </Tracks></LiveSet>
  <Other><Tracks><MidiTrack><Name><EffectiveName Value="Fake" /></Name></MidiTrack></Tracks></Other>
</Ableton>"#;
        let meta = parse_als(&gz(xml));
        assert_eq!(meta.track_names, vec!["Real"]);
    }

    #[test]
    fn nested_quote_and_gt_in_attribute_does_not_break_scan() {
        let xml = r#"<Ableton><LiveSet><Tracks>
   <MidiTrack Id="1"><Name><EffectiveName Value="A > B &amp; &quot;C&quot;" /><UserName Value="x" /></Name></MidiTrack>
  </Tracks></LiveSet></Ableton>"#;
        let meta = parse_als(&gz(xml));
        assert_eq!(meta.track_names, vec!["A > B & \"C\""]);
    }

    #[test]
    fn numeric_character_reference_is_decoded() {
        let xml = r#"<Ableton><LiveSet><Tracks>
   <MidiTrack Id="1"><Name><EffectiveName Value="Caf&#233; &#x2665;" /></Name></MidiTrack>
  </Tracks></LiveSet></Ableton>"#;
        let meta = parse_als(&gz(xml));
        assert_eq!(meta.track_names, vec!["Café ♥"]);
    }

    #[test]
    fn empty_and_garbage_inputs_yield_empty_meta() {
        assert_eq!(parse_als(&[]), AlsMeta::default());
        assert_eq!(parse_als(b"not a project file"), AlsMeta::default());
        // gzip magic but truncated stream
        assert_eq!(parse_als(&[0x1f, 0x8b, 0x08, 0x00]), AlsMeta::default());
        // valid gzip of non-XML content
        assert_eq!(parse_als(&gz("hello world")), AlsMeta::default());
    }

    #[test]
    fn missing_tempo_and_no_tracks() {
        let xml = r#"<Ableton MajorVersion="5"><LiveSet><Tracks /></LiveSet></Ableton>"#;
        let meta = parse_als(&gz(xml));
        assert_eq!(meta, AlsMeta::default());
    }

    #[test]
    fn set_tempo_wins_over_scene_tempo_regardless_of_order() {
        // Scene listed before the MainTrack tempo in document order.
        let xml = r#"<Ableton><LiveSet>
  <Scenes><Scene><Tempo><Manual Value="999" /></Tempo></Scene></Scenes>
  <MainTrack><DeviceChain><Mixer><Tempo><Manual Value="87" /></Tempo></Mixer></DeviceChain></MainTrack>
 </LiveSet></Ableton>"#;
        let meta = parse_als(&gz(xml));
        assert_eq!(meta.bpm, Some(87.0));
    }

    /// Real fixture check; runs only when the git-ignored fixture is present.
    #[test]
    fn pistolet_real_fixture_if_present() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/Pistolet.als");
        let Ok(data) = std::fs::read(&path) else {
            eprintln!("fixture not present, skipping: {}", path.display());
            return;
        };
        let meta = parse_als(&data);
        assert_eq!(meta.bpm, Some(73.0));
        assert_eq!(
            meta.track_names,
            vec![
                "Sample",
                "Drums",
                "3-Isley Brothers - Footsteps In The Dark",
                "SAMPLE BUSS",
                "DRUMBUSS",
            ]
        );
    }
}
