//! Annex-B AVC/HEVC extradata extraction for one complete single-slice AU.
//! Coded payload remains opaque. Supports complete ordered parameter sets and
//! ordinary prefix AUD/SEI; not a decoder or a parameter-set conformance check.
use fm_core::{Epoch, ErrorKind, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId};
use fm_core::packet::{PacketAnnotations, PacketHeader, SideData, SideDataKind};

const MAX_NALS: usize = 64;
const START: &[u8] = &[0, 0, 1];
const START4: &[u8] = &[0, 0, 0, 1];

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Codec { Avc, Hevc }
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Mode { Keep, Remove }
fn bad(m: &'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,m) }
fn unsupported(m: &'static str)->MediaError { MediaError::new(ErrorKind::Unsupported,m) }
fn limit(m: &'static str)->MediaError { MediaError::new(ErrorKind::ResourceLimit,m) }
fn state(m: &'static str)->MediaError { MediaError::new(ErrorKind::InvalidState,m) }

#[derive(Copy, Clone, PartialEq, Eq)]
enum Kind { Set(u8), Aud, Sei, Picture }

fn classify(codec: Codec, n: &[u8]) -> Result<Kind> {
    let (&h, _) = n.split_first().ok_or_else(||bad("empty Annex-B NAL"))?;
    if h & 128 != 0 { return Err(bad("forbidden NAL header bit")); }
    match codec {
        Codec::Avc => {
            if n.len()<2 { return Err(bad("truncated AVC NAL")); }
            let t=h&31;
            if matches!(t,5|7|8) && h&0x60==0 || matches!(t,6|9) && h&0x60!=0 { return Err(bad("invalid AVC reference header")); }
            match t {
                7|8 => Ok(Kind::Set(t-7)),
                9 => Ok(Kind::Aud),
                6 => Ok(Kind::Sei),
                1|5 if n[1]&128!=0 => Ok(Kind::Picture), // first_mb_in_slice == 0
                1|5 => Err(unsupported("AVC non-first slice")),
                _ => Err(unsupported("AVC NAL type outside extract profile")),
            }
        }
        Codec::Hevc => {
            if n.len()<3 { return Err(bad("truncated HEVC NAL")); }
            if h&1!=0 || n[1]!=1 { return Err(unsupported("layered or temporal HEVC NAL")); }
            match (h>>1)&63 {
                t@32..=34 => Ok(Kind::Set(t-32)),
                35 => Ok(Kind::Aud),
                39 => Ok(Kind::Sei),
                0|1|19|20|21 if n[2]&128!=0 => Ok(Kind::Picture), // first_slice_segment_in_pic_flag
                0|1|19|20|21 => Err(unsupported("HEVC non-first slice")),
                _ => Err(unsupported("HEVC NAL type outside extract profile")),
            }
        }
    }
}

struct Parts<'a> {
    all: Vec<(Kind,&'a[u8])>,
    extra: usize,
    removed: usize,
}
fn inspect(codec: Codec, input: &[u8]) -> Result<Parts<'_>> {
    if input.len()>crate::MAX_CODED_VIDEO_BYTES { return Err(limit("Annex-B input extent")); }
    // Scan the three-byte delimiter. Its preceding zero, if present, is
    // retained as the previous raw NAL tail; the first delimiter may have
    // exactly one initial zero byte. No normalizing opaque coded bytes.
    let mut starts=Vec::new();
    for (i,w) in input.windows(3).enumerate() {
        if w==START {
            if starts.len()>=MAX_NALS { return Err(limit("Annex-B NAL count")); }
            starts.push(i);
        }
    }
    if !matches!(starts.first(),Some(&0)|Some(&1)) || starts[0]==1 && input[0]!=0 {
        return Err(bad("Annex-B start alignment"));
    }
    let mut all=Vec::with_capacity(starts.len());
    let mut sets=0u8;
    let mut extra=0usize;
    let mut removed=1usize;
    let mut picture=false;
    let required=if codec==Codec::Avc {2}else{3};
    for (i,&start) in starts.iter().enumerate() {
        let n=&input[start+3..starts.get(i+1).copied().unwrap_or(input.len())];
        let k=classify(codec,n)?;
        if picture { return Err(unsupported("multiple slices or NAL after picture")); }
        if let Kind::Set(id)=k {
            if id!=sets { return Err(unsupported("unordered or duplicate parameter set")); }
            sets+=1;
            extra=extra.checked_add(START4.len()+n.len()).ok_or_else(||limit("configuration extent"))?;
            if extra>fm_core::packet::MAX_ANNOTATION_BYTES { return Err(limit("configuration annotation limit")); }
        } else {
            if k==Kind::Aud && i!=0 { return Err(unsupported("AUD must lead access unit")); }
            removed=removed.checked_add(START.len()+n.len()).ok_or_else(||limit("filtered extent"))?;
            if k==Kind::Picture { picture=true; }
        }
        all.push((k,n));
    }
    if !picture { return Err(unsupported("single coded picture required")); }
    if sets!=0 && sets!=required { return Err(unsupported("incomplete parameter-set group")); }
    Ok(Parts{all,extra,removed})
}

pub struct ExtractExtra {
    codec: Codec, mode: Mode, budget: MemoryBudget, stream: StreamId, epoch: Epoch, closed: bool,
}
impl ExtractExtra {
    pub fn new(codec:Codec,mode:Mode,budget:MemoryBudget,stream:StreamId,epoch:Epoch)->Self {
        Self{codec,mode,budget,stream,epoch,closed:false}
    }
    pub fn transform(&mut self, input:&Packet)->Result<Packet>{
        if self.closed || input.stream()!=self.stream || input.epoch()!=self.epoch { return Err(state("closed or stale extract_extradata session")); }
        if input.flags().corrupt||input.flags().discard || !input.side_data().is_empty() {
            return Err(unsupported("corrupt/discard or pre-existing side data not admitted"));
        }
        let parts=inspect(self.codec,input.payload().as_slice())?;
        if parts.extra==0 { return Ok(input.clone()); } // no new configuration; retain exact bytes.
        let remove=self.mode==Mode::Remove;
        let need=parts.extra.checked_add(if remove {parts.removed}else{0}).and_then(|x|x.checked_mul(2)).ok_or_else(||limit("filter allocation extent"))?;
        if need>self.budget.limit().saturating_sub(self.budget.used()) { return Err(limit("extract_extradata budget")); }
        let mut extra=Vec::new();
        extra.try_reserve_exact(parts.extra).map_err(|_|limit("configuration allocation"))?;
        let mut out=Vec::new();
        if remove {
            out.try_reserve_exact(parts.removed).map_err(|_|limit("filtered payload allocation"))?;
            out.push(0);
        }
        for (k,n) in parts.all {
            if matches!(k,Kind::Set(_)) {
                extra.extend_from_slice(START4);
                extra.extend_from_slice(n);
            } else if remove {
                out.extend_from_slice(START);
                out.extend_from_slice(n);
            }
        }
        let mut annotations=PacketAnnotations::default();
        for entry in input.metadata(){annotations.push_tag(entry.clone())?;}
        annotations.push_side(SideData{kind:SideDataKind::CodecConfiguration,data:SharedBytes::copy_from_slice(&self.budget,&extra)?})?;
        let payload=if remove { SharedBytes::copy_from_slice(&self.budget,&out)? } else {input.payload().clone()};
        Packet::new(input.stream(),input.epoch(),payload,PacketHeader{pts:input.pts(),dts:input.dts(),duration:input.duration(),position:input.position(),flags:input.flags()},annotations)
    }
    pub fn finish(&mut self)->Result<()> {
        if self.closed {return Err(state("extract_extradata already finished"));}
        self.closed=true; Ok(())
    }
    pub fn reset(&mut self,new_epoch:Epoch)->Result<()> {
        if new_epoch.0<=self.epoch.0 {return Err(state("extract_extradata reset requires newer epoch"));}
        self.epoch=new_epoch;self.closed=false;Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_core::{TimeBase,Timestamp};
    use fm_core::packet::{PacketFlags,MetadataEntry};
    fn make(bytes:&[u8],budget:&MemoryBudget)->Packet {
        let base=TimeBase::new(1,25).unwrap();
        let mut a=PacketAnnotations::default();
        a.push_tag(MetadataEntry{namespace:*b"TEST", key:SharedBytes::copy_from_slice(budget,b"k").unwrap(),value:SharedBytes::copy_from_slice(budget,b"v").unwrap()}).unwrap();
        Packet::new(StreamId(3),Epoch(1),SharedBytes::copy_from_slice(budget,bytes).unwrap(),PacketHeader{pts:Some(Timestamp::new(2,base)),dts:Some(Timestamp::new(-1,base)),duration:Some(Timestamp::new(1,base)),position:Some(9),flags:PacketFlags{key:true,..Default::default()}},a).unwrap()
    }
    #[test]
    fn exact_annexb_side_data_keep_remove_clock_and_reset() {
        let input=[0,0,0,1,0x67,0x42,0,0,0,1,0x68,0x80,0,0,1,0x65,0x80];
        let expected=[0,0,0,1,0x67,0x42,0,0,0,0,1,0x68,0x80];
        let budget=MemoryBudget::new(1024);
        let p=make(&input,&budget);
        for mode in [Mode::Keep,Mode::Remove] {
            let mut f=ExtractExtra::new(Codec::Avc,mode,budget.clone(),StreamId(3),Epoch(1));
            let out=f.transform(&p).unwrap();
            assert_eq!(out.side_data()[0].kind,SideDataKind::CodecConfiguration);
            assert_eq!(out.side_data()[0].data.as_slice(),expected);
            if mode==Mode::Keep { assert_eq!(out.payload().as_slice().as_ptr(),p.payload().as_slice().as_ptr()); }
            else {assert_eq!(out.payload().as_slice(),[0,0,0,1,0x65,0x80]);}
            assert_eq!((out.pts(),out.dts(),out.duration(),out.position(),out.flags()),(p.pts(),p.dts(),p.duration(),p.position(),p.flags()));
            assert_eq!(out.metadata()[0].value.as_slice(),b"v");
            assert!(f.transform(&out).is_err()); // do not overwrite existing configuration
            let p2=make(&[0,0,1,0x41,0x80],&budget);
            let out2=f.transform(&p2).unwrap();
            assert!(out2.side_data().is_empty());
            assert_eq!(out2.payload().as_slice().as_ptr(),p2.payload().as_slice().as_ptr());
            f.finish().unwrap(); assert!(f.transform(&p).is_err());assert!(f.reset(Epoch(1)).is_err());
            f.reset(Epoch(2)).unwrap(); assert!(f.transform(&p).is_err());
        }
        assert!(p.side_data().is_empty());
        drop(p);assert_eq!(budget.used(),0);
    }
    #[test]
    fn refuse_partial_sets_multiple_pictures_misalignment_and_budget(){
        for bytes in [
            vec![0,0,1,0x67,0x42,0,0,1,0x65,0x80],
            vec![0,0,1,0x65,0x80,0,0,1,0x65,0x80],
            vec![9,0,0,1,0x65,0x80],
            vec![0,0,1,0x65,0x01],
        ] {assert!(inspect(Codec::Avc,&bytes).is_err());}
        let input=[0,0,1,0x67,0x42,0,0,1,0x68,0x80,0,0,1,0x65,0x80];
        let budget=MemoryBudget::new(20);
        let p=make(&input,&budget);
        let mut f=ExtractExtra::new(Codec::Avc,Mode::Remove,budget.clone(),StreamId(3),Epoch(1));
        let before=budget.used();assert!(f.transform(&p).is_err());assert_eq!(budget.used(),before);assert!(p.side_data().is_empty());
    }
}
