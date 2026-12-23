//! CORE-01: declaration for a specific container format/profile. No provider
//! registration, probing, path processing or file I/O. A hint is never evidence
//! that bytes are valid or that this runtime can read, seek or write them.
use crate::{ErrorKind, MediaError, Result};
use crate::provenance::SeekNeed;

/// Each direction of a format profile has an independent declaration. SeekNeed
/// describes a physical transport requirement, not support for a timeline seek.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DirectionDecl {
    Unknown,
    Unsupported,
    Declared { transport_seek: SeekNeed },
}

/// Timeline seek by a demuxer is a separate operation from initial demux/probe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimelineSeekDecl { Unknown, Unsupported, Declared }

pub const MAX_HINTS_PER_KIND: usize = 32;
pub const MAX_NAME_BYTES: usize = 64;
pub const MAX_EXTENSION_BYTES: usize = 16;
pub const MAX_MIME_BYTES: usize = 128;

/// Immutable allocation-free borrowed metadata. Lists use strictly increasing
/// canonical lowercase ASCII strings; no hidden normalization, deduplication
/// or process-global registry. The optional profile separates e.g. fragmented
/// mux behavior from ordinary mux behavior without guessing from a suffix.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FormatDesc<'a> {
    name: &'a str,
    profile: Option<&'a str>,
    extensions: &'a [&'a str],
    mime: &'a [&'a str],
    read: DirectionDecl,
    write: DirectionDecl,
    timeline_seek: TimelineSeekDecl,
}

fn invalid(message: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, message) }
fn limit(message: &'static str) -> MediaError { MediaError::new(ErrorKind::ResourceLimit, message) }
fn alnum(b: u8) -> bool { b.is_ascii_lowercase() || b.is_ascii_digit() }

fn token(s: &str, extra: &[u8]) -> bool {
    s.bytes().next().is_some_and(alnum) && s.bytes().all(|b| alnum(b) || extra.contains(&b))
}
fn hints(list: &[&str], max_bytes: usize, validate: fn(&str) -> bool) -> Result<()> {
    if list.len() > MAX_HINTS_PER_KIND { return Err(limit("too many format hints")); }
    let mut previous: Option<&str> = None;
    for &s in list {
        if s.len() > max_bytes { return Err(limit("format hint too long")); }
        if !validate(s) { return Err(invalid("noncanonical format hint")); }
        if previous.is_some_and(|p| p >= s) { return Err(invalid("format hints not strictly ordered")); }
        previous = Some(s);
    }
    Ok(())
}

impl<'a> FormatDesc<'a> {
    /// Hints are plain extensions (no leading dot), or restricted media types
    /// (one slash, no wildcard/parameters). This is not a general MIME parser.
    pub fn new(name: &'a str, profile: Option<&'a str>, extensions: &'a [&'a str],
               mime: &'a [&'a str], read: DirectionDecl, write: DirectionDecl,
               timeline_seek: TimelineSeekDecl) -> Result<Self> {
        for s in [Some(name), profile].into_iter().flatten() {
            if s.len() > MAX_NAME_BYTES { return Err(limit("format identifier too long")); }
            if !token(s, b"-_") { return Err(invalid("noncanonical format identifier")); }
        }
        hints(extensions, MAX_EXTENSION_BYTES, |s| token(s, b""))?;
        hints(mime, MAX_MIME_BYTES, |s| s.split_once('/').is_some_and(|(ty, sub)|
            token(ty, b"-.+") && token(sub, b"-.+")))?;
        if read == DirectionDecl::Unsupported && timeline_seek == TimelineSeekDecl::Declared {
            return Err(invalid("timeline seek contradicts absent demux direction"));
        }
        Ok(Self { name, profile, extensions, mime, read, write, timeline_seek })
    }
    pub fn name(&self) -> &'a str { self.name }
    pub fn profile(&self) -> Option<&'a str> { self.profile }
    pub fn extensions(&self) -> &'a [&'a str] { self.extensions }
    pub fn mime_types(&self) -> &'a [&'a str] { self.mime }
    pub fn read(&self) -> DirectionDecl { self.read }
    pub fn write(&self) -> DirectionDecl { self.write }
    pub fn timeline_seek(&self) -> TimelineSeekDecl { self.timeline_seek }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn unknown<'a>(ext: &'a [&'a str], mime: &'a [&'a str]) -> Result<FormatDesc<'a>> {
        FormatDesc::new("fmt", None, ext, mime, DirectionDecl::Unknown, DirectionDecl::Unknown,
                        TimelineSeekDecl::Unknown)
    }

    #[test]
    fn hints_do_not_imply_operations() {
        let d = unknown(&["m4a", "mp4"], &["audio/mp4", "video/mp4"]).unwrap();
        assert_eq!(d.extensions(), &["m4a", "mp4"]);
        assert_eq!(d.mime_types(), &["audio/mp4", "video/mp4"]);
        assert_eq!(d.profile(), None);
        assert_eq!(d.name(), "fmt");
        assert_eq!(d.read(), DirectionDecl::Unknown);
        assert_eq!(d.write(), DirectionDecl::Unknown);
        assert_eq!(d.timeline_seek(), TimelineSeekDecl::Unknown);
    }

    #[test]
    fn distinguish_profile_and_transport_seek_from_timeline_seek() {
        let output = DirectionDecl::Declared { transport_seek: SeekNeed::NotRequired };
        let d = FormatDesc::new("fixture", Some("fragmented"), &[], &[],
            DirectionDecl::Unsupported, output, TimelineSeekDecl::Unsupported).unwrap();
        assert_eq!(d.profile(), Some("fragmented"));
        assert_eq!(d.write(), output);
        let input = DirectionDecl::Declared { transport_seek: SeekNeed::Required };
        let r = FormatDesc::new("fixture", None, &[], &[], input, DirectionDecl::Unknown,
                                TimelineSeekDecl::Unsupported).unwrap();
        assert_eq!(r.read(), input);
        assert_eq!(r.timeline_seek(), TimelineSeekDecl::Unsupported);
        assert!(FormatDesc::new("fixture", None, &[], &[], DirectionDecl::Unsupported,
            output, TimelineSeekDecl::Declared).is_err());
    }

    #[test]
    fn reject_ambiguous_hints_and_invalid_tokens() {
        for e in ["", ".mp4", "MP4", "a/b", "*.mp4"] { assert!(unknown(&[e], &[]).is_err()); }
        for m in ["video", "a/b/c", "*/mp4", "video/mp4;x=y", "x/", "/x"] {
            assert!(unknown(&[], &[m]).is_err());
        }
        assert!(unknown(&["a", "a"], &[]).is_err());
        assert!(unknown(&["b", "a"], &[]).is_err());
        assert!(unknown(&[], &["video/x-a+b"]).is_ok());
    }

    #[test]
    fn enforce_declaration_limits_and_identifier_grammar() {
        let bad_name = "a".repeat(MAX_NAME_BYTES + 1);
        assert_eq!(FormatDesc::new(&bad_name, None, &[], &[], DirectionDecl::Unknown,
            DirectionDecl::Unknown, TimelineSeekDecl::Unknown).unwrap_err().kind, ErrorKind::ResourceLimit);
        assert!(FormatDesc::new("a", Some(""), &[], &[], DirectionDecl::Unknown,
            DirectionDecl::Unknown, TimelineSeekDecl::Unknown).is_err());
        assert_eq!(unknown(&["a"; MAX_HINTS_PER_KIND + 1], &[]).unwrap_err().kind, ErrorKind::ResourceLimit);
        let long = "x".repeat(MAX_EXTENSION_BYTES + 1);
        assert_eq!(unknown(&[long.as_str()], &[]).unwrap_err().kind, ErrorKind::ResourceLimit);
    }
}
