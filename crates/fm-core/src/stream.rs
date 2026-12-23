//! Stream metadata for one epoch; describes but does not open a codec.
use crate::{Epoch, ErrorKind, MediaError, Result, SharedBytes, StreamId, TimeBase, TrackId};
use crate::packet::{MetadataEntry, PacketAnnotations, SideData};
use crate::registry::MediaKind;
use crate::params::CodecParams;

pub const MAX_CODEC_NAME_BYTES: usize = 128;
pub const MAX_EXTRADATA_BYTES: usize = 4 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dispositions { pub default: bool, pub forced: bool, pub attached_pic: bool }

#[derive(Clone, Debug, Default)]
pub struct StreamOptions {
    pub time_base: Option<TimeBase>, pub codec_tag: Option<u32>,
    pub extradata: Option<SharedBytes>, pub dispositions: Dispositions,
    pub annotations: PacketAnnotations,
    pub params: Option<CodecParams>,
    pub track_id: Option<TrackId>,
}

/// Bounded caller-supplied language token. This is a conservative ASCII
/// envelope, not a language registry lookup or full BCP 47 validator. The
/// provider may preserve a nonrepresentable original value as raw metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StreamLanguage(String);
impl StreamLanguage {
    pub const MAX_BYTES: usize = 63;
    pub fn new(tag: &str) -> Result<Self> {
        if tag.len() > Self::MAX_BYTES {
            return Err(MediaError::new(ErrorKind::ResourceLimit, "stream language too long"));
        }
        let mut parts = tag.split('-');
        let first = parts.next().unwrap_or("");
        if first.is_empty() || first.len() > 8 || !first.bytes().all(|c| c.is_ascii_alphabetic()) ||
            !parts.all(|s| !s.is_empty() && s.len() <= 8 && s.bytes().all(|c| c.is_ascii_alphanumeric())) {
            return Err(MediaError::new(ErrorKind::InvalidData, "invalid stream language token"));
        }
        let mut text = String::new();
        text.try_reserve_exact(tag.len()).map_err(|_| MediaError::new(ErrorKind::ResourceLimit, "stream language allocation"))?;
        text.push_str(tag);
        Ok(Self(text))
    }
    pub fn as_str(&self) -> &str { &self.0 }
}

/// Explicit declaration for data carried by packets, not a decoder or a parser.
/// initial_frame counts actual frames, NOT the digits of a printed label.
/// None is unknown; no timestamp, label, timezone or wall-clock origin inferred.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataRole {
    TimedMetadata { namespace: [u8; 4], schema: u32 },
    Timecode { rate: crate::params::FrameRate, numbering: TimecodeNumbering, initial_frame: Option<i64> },
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimecodeNumbering { Unknown, NonDrop, Drop }
/// Explicitly bound observations retain all raw bytes, annotations and timing.
#[derive(Clone, Copy, Debug)]
pub struct TimedDataRef<'a> { role: DataRole, packet: &'a crate::Packet }
impl<'a> TimedDataRef<'a> {
    pub fn role(self) -> DataRole { self.role }
    pub fn packet(self) -> &'a crate::Packet { self.packet }
}

#[derive(Clone, Debug)]
pub struct StreamDesc {
    id: StreamId, epoch: Epoch, kind: MediaKind, name: String, options: StreamOptions,
    language: Option<StreamLanguage>, data_role: Option<DataRole>,
}
impl StreamDesc {
    pub fn new(id: StreamId, epoch: Epoch, kind: MediaKind, codec_name: &str,
               options: StreamOptions) -> Result<Self> {
        if codec_name.len() > MAX_CODEC_NAME_BYTES {
            return Err(MediaError::new(ErrorKind::ResourceLimit, "stream codec name length"));
        }
        if !codec_name.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            || !codec_name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b,b'_'|b'.'|b'-')) {
            return Err(MediaError::new(ErrorKind::InvalidData, "invalid stream codec identifier"));
        }
        if options.extradata.as_ref().is_some_and(|b| b.len() > MAX_EXTRADATA_BYTES) {
            return Err(MediaError::new(ErrorKind::ResourceLimit, "stream codec extradata limit"));
        }
        if let Some(params)=&options.params { params.validate_for(kind)?; }
        let mut name = String::new();
        name.try_reserve_exact(codec_name.len()).map_err(|_| MediaError::new(ErrorKind::ResourceLimit,"stream codec identifier allocation"))?;
        name.push_str(codec_name);
        Ok(Self { id, epoch, kind, name, options, language: None, data_role: None })
    }
    pub fn with_language(mut self, lang: StreamLanguage) -> Self { self.language = Some(lang); self }
    pub fn language(&self) -> Option<&StreamLanguage> { self.language.as_ref() }
    pub fn with_data_role(mut self, role: DataRole) -> Result<Self> {
        if self.kind != MediaKind::Data {
            return Err(MediaError::new(ErrorKind::InvalidData, "timed data role needs a data stream"));
        }
        // Only these two conventional drop-frame rate declarations are modeled.
        // Do not silently reinterpret other drop-frame conventions as non-drop.
        if let DataRole::Timecode { rate, numbering: TimecodeNumbering::Drop, .. } = role {
            if !matches!((rate.numerator(), rate.denominator()), (30_000, 1001) | (60_000, 1001)) {
                return Err(MediaError::new(ErrorKind::Unsupported, "unmodeled drop-frame rate"));
            }
        }
        self.data_role = Some(role);
        Ok(self)
    }
    pub fn data_role(&self) -> Option<DataRole> { self.data_role }
    pub fn bind_data_packet<'a>(&self, packet: &'a crate::Packet) -> Result<TimedDataRef<'a>> {
        if packet.stream() != self.id || packet.epoch() != self.epoch {
            return Err(MediaError::new(ErrorKind::InvalidState, "wrong data stream or epoch"));
        }
        let role = self.data_role.ok_or(MediaError::new(ErrorKind::Unsupported, "undeclared timed data role"))?;
        Ok(TimedDataRef { role, packet })
    }
    pub fn id(&self) -> StreamId { self.id }
    pub fn track_id(&self) -> Option<TrackId> { self.options.track_id }
    pub fn epoch(&self) -> Epoch { self.epoch }
    pub fn kind(&self) -> MediaKind { self.kind }
    pub fn codec_name(&self) -> &str { &self.name }
    pub fn time_base(&self) -> Option<TimeBase> { self.options.time_base }
    pub fn codec_tag(&self) -> Option<u32> { self.options.codec_tag }
    pub fn extradata(&self) -> Option<&SharedBytes> { self.options.extradata.as_ref() }
    pub fn params(&self) -> Option<&CodecParams> { self.options.params.as_ref() }
    pub fn dispositions(&self) -> Dispositions { self.options.dispositions }
    pub fn metadata(&self) -> &[MetadataEntry] { self.options.annotations.metadata() }
    pub fn side_data(&self) -> &[SideData] { self.options.annotations.side_data() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemoryBudget, packet::SideDataKind};
    fn bytes(v: &[u8]) -> SharedBytes { SharedBytes::copy_from_slice(&MemoryBudget::new(v.len()), v).unwrap() }
    fn stream(name: &str, o: StreamOptions) -> Result<StreamDesc> {
        StreamDesc::new(StreamId(3), Epoch(4), MediaKind::Video, name, o)
    }
    #[test]
    fn preserves_opaque_bytes_order_and_unknown_timing() {
        let mut o = StreamOptions { codec_tag: Some(0), extradata: Some(bytes(&[0,255])),
            dispositions: Dispositions { default:true, forced:false, attached_pic:true }, ..Default::default() };
        for value in [9u8, 1] { o.annotations.push_tag(MetadataEntry { namespace:*b"raw ", key:bytes(b"x"), value:bytes(&[value]) }).unwrap(); }
        o.annotations.push_side(SideData { kind:SideDataKind::Opaque { namespace:*b"demx", type_id:99 }, data:bytes(&[0xfe]) }).unwrap();
        let s=stream("example.1",o).unwrap();
        assert_eq!((s.id(),s.epoch(),s.kind()),(StreamId(3),Epoch(4),MediaKind::Video));
        assert_eq!((s.time_base(),s.codec_tag()),(None,Some(0))); assert!(s.dispositions().attached_pic);
        assert_eq!(s.extradata().unwrap().as_slice(),&[0,255]); assert_eq!(s.side_data()[0].data.as_slice(),&[0xfe]);
        assert_eq!(s.metadata().iter().map(|m|m.value.as_slice()[0]).collect::<Vec<_>>(),vec![9,1]);
    }
    #[test]
    fn names_and_extradata_are_bounded_without_truncation() {
        for bad in ["", "../bad", "a/b", "λ", "x\0y"] { assert_eq!(stream(bad,Default::default()).unwrap_err().kind,ErrorKind::InvalidData); }
        assert!(stream(&"x".repeat(MAX_CODEC_NAME_BYTES),Default::default()).is_ok());
        assert_eq!(stream(&"x".repeat(MAX_CODEC_NAME_BYTES+1),Default::default()).unwrap_err().kind,ErrorKind::ResourceLimit);
        let o=StreamOptions { extradata:Some(bytes(&vec![0;MAX_EXTRADATA_BYTES+1])), ..Default::default() };
        assert_eq!(stream("pcm",o).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert!(stream("pcm",Default::default()).unwrap().extradata().is_none());
    }
    #[test]
    fn typed_params_are_validated_at_stream_ingress() {
        use crate::params::{CodecParams,MediaParams,VideoParams,CodedSize};
        let wrong=StreamOptions{params:Some(CodecParams::unspecified(MediaKind::Audio)),..Default::default()};
        assert_eq!(stream("fixture",wrong).unwrap_err().kind,ErrorKind::InvalidData);
        let mut params=CodecParams::unspecified(MediaKind::Video);
        params.media=MediaParams::Video(VideoParams{coded:Some(CodedSize{width:3,height:5}),..Default::default()});
        let desc=stream("fixture",StreamOptions{params:Some(params.clone()),..Default::default()}).unwrap();
        assert_eq!(desc.params(),Some(&params));
        assert!(stream("fixture",Default::default()).unwrap().params().is_none());
    }

    #[test]
    fn track_identity_is_explicit_and_not_inferred_from_stream(){
        let a=stream("fixture",Default::default()).unwrap();
        assert_eq!(a.track_id(),None);
        let b=stream("fixture",StreamOptions{track_id:Some(TrackId(0)),..Default::default()}).unwrap();
        assert_eq!(b.track_id(),Some(TrackId(0)));assert_eq!(b.id(),a.id());
    }

    #[test]
    fn language_is_explicit_bounded_case_preserving_and_not_guessed() {
        let v = stream("fixture", Default::default()).unwrap();
        assert_eq!(v.language(), None);
        let v = v.with_language(StreamLanguage::new("zh-Hant-TW").unwrap());
        assert_eq!(v.language().unwrap().as_str(), "zh-Hant-TW");
        assert_eq!(StreamLanguage::new("und").unwrap().as_str(), "und");
        for bad in ["", "-ru", "r9", "en--US", "ru-", "en x", "en-из", "abcdefghi"] {
            assert_eq!(StreamLanguage::new(bad).unwrap_err().kind, ErrorKind::InvalidData);
        }
        assert_eq!(StreamLanguage::new(&"a".repeat(64)).unwrap_err().kind, ErrorKind::ResourceLimit);
    }
    #[test]
    fn timed_data_binding_does_not_sniff_parse_or_invent_pts() {
        let data = || StreamDesc::new(StreamId(3), Epoch(4), MediaKind::Data, "raw", Default::default()).unwrap();
        let packet = |id,e| crate::Packet::new(StreamId(id),Epoch(e),bytes(&[0xff,1]),Default::default(),Default::default()).unwrap();
        let p = packet(3,4);
        let role = DataRole::TimedMetadata {namespace: *b"test", schema: 0};
        assert_eq!(data().bind_data_packet(&p).unwrap_err().kind, ErrorKind::Unsupported);
        let desc = data().with_data_role(role).unwrap();
        let view = desc.bind_data_packet(&p).unwrap();
        assert_eq!(view.role(), role);
        assert!(std::ptr::eq(view.packet(), &p));
        assert_eq!(view.packet().pts(), None);
        assert_eq!(view.packet().payload().as_slice(), &[0xff,1]);
        for (id,e) in [(7,4),(3,3)] {
            assert_eq!(desc.bind_data_packet(&packet(id,e)).unwrap_err().kind, ErrorKind::InvalidState);
        }
        assert!(stream("fixture",Default::default()).unwrap().with_data_role(role).is_err());
    }
    #[test]
    fn timecode_rate_and_numbering_are_explicit_and_independent_of_timebase() {
        use crate::params::FrameRate;
        let data = || StreamDesc::new(StreamId(7),Epoch(2),MediaKind::Data,"raw",Default::default()).unwrap();
        for start in [None,Some(0),Some(-1)] {
            let role = DataRole::Timecode { rate: FrameRate::new(60_000,2002).unwrap(), numbering: TimecodeNumbering::Drop, initial_frame: start };
            let d = data().with_data_role(role).unwrap();
            assert_eq!(d.data_role(), Some(role));
            assert_eq!(d.time_base(), None);
        }
        let rate=FrameRate::new(25,1).unwrap();
        assert_eq!(data().with_data_role(DataRole::Timecode{rate,numbering:TimecodeNumbering::Drop,initial_frame:None}).unwrap_err().kind,ErrorKind::Unsupported);
        assert!(data().with_data_role(DataRole::Timecode{rate,numbering:TimecodeNumbering::Unknown,initial_frame:None}).is_ok());
    }

}
