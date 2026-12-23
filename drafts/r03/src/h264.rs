//! Narrow AVC framing filter, not an H.264 decoder. One complete access unit
//! (AU) per sample. The immutable session retains avcC parameter sets; each
//! IDR AU is self-contained, not dependent on the previous call. Media data
//! and emulation prevention bytes are copied verbatim, not re-encoded.
//! Accept basic Baseline/Main/High records and ordinary, ordered slices;
//! only prefix user_data_unregistered SEI (opaque UUID + bytes);
//! timing/buffering SEI, extensions, partitions, dynamic configuration and field/picture parsing
//! are outside this profile. Prefix inspection is not SPS/slice conformance
//! validation. No DTS/PTS inference, reordering, or parameter-ID rewriting.
use crate::MAX_CODED_VIDEO_BYTES;
use fm_core::{ErrorKind, MediaError, Result};

const CONFIG_BYTES: usize = 1 << 20;
const MAX_NALS: usize = 4096;
const START: &[u8] = &[0, 0, 0, 1];

fn bad(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::InvalidData, msg) }
fn limit(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::ResourceLimit, msg) }
fn unsupported(msg: &'static str) -> MediaError { MediaError::new(ErrorKind::Unsupported, msg) }

struct Cursor<'a>(&'a [u8]);
impl<'a> Cursor<'a> {
    fn take(&mut self, n:usize) -> Result<&'a [u8]> {
        let (head,rest)=self.0.split_at_checked(n).ok_or_else(||bad("truncated AVC record or NAL"))?;
        self.0=rest; Ok(head)
    }
    fn byte(&mut self) -> Result<u8> { Ok(self.take(1)?[0]) }
    fn nal(&mut self, width:usize) -> Result<&'a [u8]> {
        let n=self.take(width)?.iter().fold(0u32,|a,&b| (a<<8)|u32::from(b));
        let n=usize::try_from(n).map_err(|_|limit("NAL length does not fit host index"))?;
        if n<2 {return Err(bad("empty AVC NAL or missing NAL body"));}
        self.take(n)
    }
}

fn nal_type(data:&[u8]) -> Result<u8> {
    let h=*data.first().ok_or_else(||bad("missing NAL header"))?;
    if h & 0x80 != 0 {return Err(bad("forbidden_zero_bit is set"));}
    let kind=h&31;
    if matches!(kind,5|7|8) && h&0x60==0 || matches!(kind,6|9) && h&0x60!=0 {
        return Err(bad("invalid nal_ref_idc for NAL type"));
    }
    let mut zeros=0u8;
    for (i,&b) in data[1..].iter().enumerate() {
        if zeros==2 {
            match b {
                0..=2 => return Err(bad("unescaped delimiter inside AVC NAL")),
                3 => {
                    // A terminal EPB can protect a VCL cabac_zero_word.
                    match data.get(i+2) {
                        Some(&next) if next>3 => return Err(bad("invalid AVC emulation prevention")),
                        None if !matches!(kind,1|5) => return Err(bad("trailing emulation prevention byte")),
                        _ => (),
                    }
                    zeros=0; continue;
                }
                _ => (),
            }
        }
        zeros=if b==0 {zeros+1} else {0};
    }
    Ok(kind)
}

// Only user_data_unregistered can precede injected SPS/PPS in this profile:
// it has no dependency on either. Walk the *unescaped* payload lengths,
// without copying the entire SEI, and require the exact byte-aligned end.
fn check_prefix_sei(n:&[u8])->Result<()> {
    let mut zeros=0u8;
    let mut rbsp=n[1..].iter().copied().filter(move |&b| {
        if zeros==2 && b==3 {zeros=0;false} else {
            zeros=if b==0 {zeros+1} else {0};true
        }
    });
    let mut count=0usize;
    loop {
        let typ=rbsp.next().ok_or_else(||bad("missing SEI trailing bits"))?;
        if typ==0x80 {
            if count!=0 && rbsp.next().is_none() {return Ok(());}
            return Err(bad("invalid SEI termination or unsupported message"));
        }
        if typ!=5 {return Err(unsupported("only user_data_unregistered SEI is supported"));}
        if count>=MAX_NALS {return Err(limit("excessive SEI message count"));}
        count+=1;
        let mut size=0usize;
        loop {
            let b=rbsp.next().ok_or_else(||bad("truncated SEI payload size"))?;
            size=size.checked_add(usize::from(b)).ok_or_else(||limit("SEI size overflow"))?;
            if size>n.len() {return Err(bad("SEI payload exceeds NAL"));}
            if b!=255 {break;}
        }
        if size<16 {return Err(bad("SEI user data lacks 16-byte UUID"));}
        for _ in 0..size {
            rbsp.next().ok_or_else(||bad("truncated SEI user data"))?;
        }
    }
}

// Only bounded prefix fields are needed: profile bytes and parameter-set IDs,
// or first_mb_in_slice, slice_type and PPS id. Skip EPBs, retain at most 32
// RBSP bytes; no staging copy proportional to the VCL size.
struct Bits { buf:[u8;32], len:usize, pos:usize }
impl Bits {
    fn new(nal:&[u8]) -> Self {
        let mut r=Self{buf:[0;32],len:0,pos:0};
        let mut zeros=0;
        for &b in &nal[1..] {
            if zeros==2 && b==3 {zeros=0;continue;}
            r.buf[r.len]=b; r.len+=1;
            if r.len==r.buf.len(){break;}
            zeros=if b==0 {zeros+1} else {0};
        }
        r
    }
    fn bit(&mut self) -> Result<u32> {
        if self.pos >= 8*self.len {return Err(bad("truncated AVC prefix field"));}
        let v=(self.buf[self.pos/8]>>(7-self.pos%8))&1;
        self.pos+=1; Ok(u32::from(v))
    }
    fn ue(&mut self, max:u32) -> Result<u32> {
        let mut zeros=0;
        while self.bit()?==0 {
            zeros+=1;
            if zeros>31 {return Err(bad("AVC Exp-Golomb prefix exceeds bound"));}
        }
        let mut value=1u32;
        for _ in 0..zeros {value=(value<<1)|self.bit()?;}
        if value-1>max {return Err(bad("AVC prefix field out of range"));}
        Ok(value-1)
    }
}

#[derive(Debug)]
struct Set { id:usize, bytes:Vec<u8> }
/// Parameter-set state from one AVCDecoderConfigurationRecord; create a new
/// session on an explicit configuration change. Failed samples cannot mutate it.
#[derive(Debug)]
pub struct Avcc { width:usize, sps:Vec<Set>, pps:Vec<Set> }

fn reserve<T>(v:&mut Vec<T>,n:usize)->Result<()> {
    v.try_reserve_exact(n).map_err(|_|limit("AVC allocation failed"))
}
fn sps_id(n:&[u8])->Result<usize>{
    let mut b=Bits::new(n);
    if b.len<4 {return Err(bad("truncated SPS prefix"));}
    b.pos=24; Ok(b.ue(31)? as usize)
}
fn pps_ids(n:&[u8])->Result<(usize,usize)>{
    let mut b=Bits::new(n);
    Ok((b.ue(255)? as usize,b.ue(31)? as usize))
}
fn remember(v:&mut Vec<Set>,id:usize,n:&[u8])->Result<()> {
    if v.iter().any(|a| a.id==id) {return Err(bad("duplicate AVC parameter set id"));}
    let mut bytes=Vec::new(); reserve(&mut bytes,n.len())?; bytes.extend_from_slice(n);
    v.push(Set{id,bytes}); Ok(())
}

impl Avcc {
    pub fn parse(config:&[u8]) -> Result<Self> {
        if config.len()>CONFIG_BYTES {return Err(limit("avcC exceeds 1 MiB"));}
        let mut c=Cursor(config);
        if c.byte()?!=1 {return Err(unsupported("avcC configuration version"));}
        let profile=c.take(3)?;
        if !matches!(profile[0],66|77|100) {return Err(unsupported("avcC profile"));}
        if profile[1]&3!=0 {return Err(bad("SPS reserved constraint bits"));}
        let length=c.byte()?;
        if length&0xfc!=0xfc {return Err(bad("avcC reserved length bits"));}
        let width=usize::from((length&3)+1);
        if width==3 {return Err(bad("reserved three-byte AVC length width"));}
        let s=c.byte()?;
        if s&0xe0!=0xe0 {return Err(bad("avcC reserved SPS bits"));}
        let ns=usize::from(s&31);
        if ns==0 {return Err(unsupported("avcC without out-of-band SPS"));}
        let mut sps=Vec::new(); reserve(&mut sps,ns)?;
        for _ in 0..ns {
            let n=c.nal(2)?;
            if nal_type(n)?!=7 {return Err(bad("avcC SPS has wrong NAL type"));}
            let b=Bits::new(n);
            if b.len<4 || &b.buf[..3]!=profile {return Err(unsupported("inconsistent SPS profile/constraints/level"));}
            remember(&mut sps,sps_id(n)?,n)?;
        }
        let np=usize::from(c.byte()?);
        if np==0 {return Err(unsupported("avcC without out-of-band PPS"));}
        let mut pps=Vec::new();reserve(&mut pps,np)?;
        for _ in 0..np {
            let n=c.nal(2)?;
            if nal_type(n)?!=8 {return Err(bad("avcC PPS has wrong NAL type"));}
            let (id,seq)=pps_ids(n)?;
            if !sps.iter().any(|s|s.id==seq){return Err(bad("PPS refers to absent SPS"));}
            remember(&mut pps,id,n)?;
        }
        if !c.0.is_empty(){return Err(unsupported("extended or trailing avcC data"));}
        Ok(Self{width,sps,pps})
    }

    /// Convert one AU to canonical four-byte start codes. Check the complete
    /// input and final output length before allocating/emitting the result.
    /// Inject missing SPS before any PPS, and missing PPS before the first IDR.
    /// A valid prefix (e.g. AUD/SEI) keeps its relative position.
    pub fn to_annex_b(&self, sample:&[u8]) -> Result<Vec<u8>> {
        if sample.len()>MAX_CODED_VIDEO_BYTES {return Err(limit("AVC sample exceeds coded limit"));}
        let mut c=Cursor(sample);
        let mut state=Scan::default();
        let mut size=0usize;
        while !c.0.is_empty() {
            if state.count==MAX_NALS {return Err(limit("too many NALs in AVC sample"));}
            let n=c.nal(self.width)?;
            state.observe(self,n)?;
            state.count+=1;
            size=record_size(size,n.len())?;
        }
        let (kind,_,_,_)=state.slice.ok_or_else(||unsupported("sample has no coded slice"))?;
        if kind==5 {
            for s in &self.sps { if !state.sps[s.id] {size=record_size(size,s.bytes.len())?;} }
            for p in &self.pps { if !state.pps[p.id] {size=record_size(size,p.bytes.len())?;} }
        }
        let mut out=Vec::new();reserve(&mut out,size)?;
        let mut c=Cursor(sample); let mut seq_done=false; let mut pic_done=false;
        while !c.0.is_empty() {
            let n=c.nal(self.width)?;
            let typ=n[0]&31;
            if kind==5 && !seq_done && matches!(typ,8|5) {
                for s in &self.sps {if !state.sps[s.id] {emit(&mut out,&s.bytes);}}
                seq_done=true;
            }
            if kind==5 && !pic_done && typ==5 {
                for p in &self.pps {if !state.pps[p.id] {emit(&mut out,&p.bytes);}}
                pic_done=true;
            }
            emit(&mut out,n);
        }
        debug_assert_eq!(size,out.len());
        Ok(out)
    }
}

fn emit(out:&mut Vec<u8>,n:&[u8]){out.extend_from_slice(START);out.extend_from_slice(n);}
fn record_size(total:usize,n:usize)->Result<usize>{
    total.checked_add(START.len()).and_then(|v|v.checked_add(n)).filter(|&v|v<=MAX_CODED_VIDEO_BYTES)
        .ok_or_else(||limit("Annex B output exceeds coded limit"))
}
struct Scan {
    count:usize, sps:[bool;32], pps:[bool;256], seen_pps:bool,
    // type, latest first_mb, PPS id, nal_ref_idc != 0
    slice:Option<(u8,u32,usize,bool)>,
}
impl Default for Scan {
    fn default()->Self {Self{count:0,sps:[false;32],pps:[false;256],seen_pps:false,slice:None}}
}
impl Scan {
    fn observe(&mut self,cfg:&Avcc,n:&[u8])->Result<()> {
        let kind=nal_type(n)?;
        match kind {
            9 if self.count==0=>(),
            9=>return Err(unsupported("second AU or misplaced AUD")),
            6 if self.slice.is_none()=>check_prefix_sei(n)?,
            7|8=>{
                if self.slice.is_some() || kind==7 && self.seen_pps {
                    return Err(unsupported("out-of-order AVC parameter sets"));
                }
                let (id,sets,seen):(_,_,&mut [bool])=if kind==7 {
                    (sps_id(n)?,&cfg.sps,&mut self.sps)
                }else {
                    self.seen_pps=true;(pps_ids(n)?.0,&cfg.pps,&mut self.pps)
                };
                if !sets.iter().any(|s|s.id==id && s.bytes==n) {return Err(unsupported("in-band AVC configuration change"));}
                if seen[id] {return Err(unsupported("repeated in-band AVC parameter set"));}
                seen[id]=true;
            }
            1|5=>{
                let mut b=Bits::new(n);
                let first=b.ue(u32::MAX-1)?;
                let typ=b.ue(9)?%5;
                let id=b.ue(255)? as usize;
                if !cfg.pps.iter().any(|s|s.id==id) {return Err(unsupported("slice selects unconfigured PPS"));}
                if kind==5 && typ!=2 || typ>=3 {return Err(unsupported("AVC slice type outside profile"));}
                let referenced=n[0]&0x60!=0;
                match self.slice {
                    None if first!=0=>return Err(unsupported("access unit starts mid-picture")),
                    Some((k,mb,p,r)) if first<=mb || k!=kind || p!=id || referenced!=r =>
                        return Err(unsupported("multiple pictures or unsupported AVC slice order")),
                    _=>(),
                }
                self.slice=Some((kind,first,id,referenced));
            }
            _=>return Err(unsupported("AVC NAL type or ordering outside profile")),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Purpose-built framing prefixes, not claimed decodable pictures.
    const S0:&[u8]=&[0x67,66,0,30,0x80];
    const S1:&[u8]=&[0x67,66,0,30,0x40]; // ue(1)
    const P0:&[u8]=&[0x68,0xc0]; // PPS 0 -> SPS 0
    const P1:&[u8]=&[0x68,0x48]; // PPS 1 -> SPS 1
    const IDR:&[u8]=&[0x65,0xb8]; // first=0 I PPS0
    const SLICE:&[u8]=&[0x65,0x4e]; // first=1 I PPS0
    const P:&[u8]=&[0x41,0xe0]; // first=0 P PPS0
    const AUD:&[u8]=&[9,0x10];
    const SEI:&[u8]=&[6,5,16,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,0x80];
    fn packet(w:usize,nals:&[&[u8]])->Vec<u8>{
        let mut v=vec![];
        for n in nals{v.extend_from_slice(&(n.len() as u32).to_be_bytes()[4-w..]);v.extend_from_slice(n);}
        v
    }
    fn config(w:u8,sets:&[&[u8]],pics:&[&[u8]])->Vec<u8>{
        let mut v=vec![1,66,0,30,0xfc|(w-1),0xe0|sets.len() as u8];
        v.extend(packet(2,sets));v.push(pics.len() as u8);v.extend(packet(2,pics));v
    }
    fn annex(nals:&[&[u8]])->Vec<u8>{
        let mut v=vec![];for n in nals{emit(&mut v,n);}v
    }
    #[test]
    fn supported_widths_and_idr_self_containment() {
        for w in [1,2,4] {
            let f=Avcc::parse(&config(w,&[S0],&[P0])).unwrap();
            let check=|ins:&[&[u8]],outs:&[&[u8]]|assert_eq!(f.to_annex_b(&packet(w as usize,ins)).unwrap(),annex(outs));
            check(&[AUD,SEI,IDR,SLICE],&[AUD,SEI,S0,P0,IDR,SLICE]);
            check(&[P],&[P]);
            check(&[P0,IDR],&[S0,P0,IDR]);
            check(&[S0,IDR],&[S0,P0,IDR]);
            check(&[S0,P0,IDR],&[S0,P0,IDR]);
            check(&[IDR],&[S0,P0,IDR]);
        }
    }
    #[test]
    fn multi_set_hydration_inserts_only_absent_identities() {
        let f=Avcc::parse(&config(2,&[S0,S1],&[P0,P1])).unwrap();
        assert_eq!(f.to_annex_b(&packet(2,&[S1,P1,IDR])).unwrap(),annex(&[S1,S0,P1,P0,IDR]));
        assert_eq!(f.to_annex_b(&packet(2,&[S0,P0,P])).unwrap(),annex(&[S0,P0,P]));
    }
    #[test]
    fn invalid_config_never_yields_partial_session() {
        let valid=config(4,&[S0],&[P0]);
        for n in 0..valid.len() {assert!(Avcc::parse(&valid[..n]).is_err());}
        for (i,v) in [(0,2),(1,88),(2,3),(4,3),(4,0xfe),(5,1),(5,0xe0)] {
            let mut x=valid.clone();x[i]=v;assert!(Avcc::parse(&x).is_err());
        }
        let mut extra=valid.clone();extra.extend_from_slice(&[0xfd,0xf8,0xf8,0]);
        assert_eq!(Avcc::parse(&extra).unwrap_err().kind,ErrorKind::Unsupported);
        for bad_cfg in [config(2,&[S0,S0],&[P0]),config(2,&[S0],&[P0,P0]),
            config(2,&[S0],&[P1]),config(2,&[P0],&[P0]),config(2,&[S0],&[])] {
            assert!(Avcc::parse(&bad_cfg).is_err());
        }
    }
    #[test]
    fn malformed_or_unsupported_au_fails_atomically() {
        let f=Avcc::parse(&config(2,&[S0],&[P0])).unwrap();
        for nals in [vec![S0],vec![S0,S0,IDR],vec![P0,S0,IDR],vec![P0,P0,IDR],vec![IDR,S0],
            vec![IDR,IDR],vec![IDR,P],vec![SLICE],vec![SEI,AUD,IDR],vec![IDR,SEI],
            vec![&[0xe5,0xb8]],vec![&[0x05,0xb8]],vec![&[0x65,0xe0]],
            vec![&[0x65,0xb4]],vec![&[0x65,0xb8,0,0,1,7]],vec![&[0x65,0xb8,0,0,3,7]],
            vec![&[0x67,66,0,30,0x81],IDR],vec![&[0x09]],vec![&[0x62,0x80]]] {
            assert!(f.to_annex_b(&packet(2,&nals)).is_err(),"{nals:?}");
        }
        for malformed in [vec![],vec![0],vec![0,0],vec![0,5,0x65,0xb8],
                          vec![0,2,0x65,0xb8,0],vec![0,2,0x65,0xb8,0,0]] {
            assert!(f.to_annex_b(&malformed).is_err());
        }
        let escaped=&[0x65,0xb8,0,0,3,1,0x80][..];
        assert_eq!(f.to_annex_b(&packet(2,&[escaped])).unwrap(),annex(&[S0,P0,escaped]));
    }
    #[test]
    fn only_well_framed_sps_independent_prefix_sei_is_allowed() {
        let f=Avcc::parse(&config(2,&[S0],&[P0])).unwrap();
        let process=|sei:&[u8]|f.to_annex_b(&packet(2,&[sei,IDR]));
        assert_eq!(process(&[6,0,1,0x80,0x80]).unwrap_err().kind,ErrorKind::Unsupported); // buffering_period
        assert!(process(&[6,1,1,0x80,0x80]).is_err()); // pic_timing
        assert!(process(&[6,0x80]).is_err());
        assert!(process(&[6,5,1,0xa0,0x80]).is_err()); // UUID too short
        assert!(process(&SEI[..SEI.len()-1]).is_err());
        let mut bad=SEI.to_vec();bad[2]=17;assert!(process(&bad).is_err());
        let mut bad=SEI.to_vec();bad.push(0x80);assert!(process(&bad).is_err());
        // Escape one start-code pattern within the opaque UUID; the message
        // length is 16 RBSP bytes, not its 17 escaped bytes.
        let escaped=&[6,5,16,0,0,3,1,4,5,6,7,8,9,10,11,12,13,14,15,16,0x80];
        assert_eq!(process(escaped).unwrap(),annex(&[escaped,S0,P0,IDR]));
        let mut multi=SEI[..SEI.len()-1].to_vec();multi.extend_from_slice(&SEI[1..]);
        assert_eq!(process(&multi).unwrap(),annex(&[&multi,S0,P0,IDR]));
    }

    #[test]
    fn input_count_size_and_expansion_caps() {
        let f=Avcc::parse(&config(4,&[S0],&[P0])).unwrap();
        let many=vec![SEI;MAX_NALS+1];
        assert_eq!(f.to_annex_b(&packet(4,&many)).unwrap_err().kind,ErrorKind::ResourceLimit);
        let mut large=vec![0xaa;MAX_CODED_VIDEO_BYTES];
        let n=(large.len()-4) as u32;large[..4].copy_from_slice(&n.to_be_bytes());
        large[4]=0x65;large[5]=0xb8;
        assert_eq!(f.to_annex_b(&large).unwrap_err().kind,ErrorKind::ResourceLimit); // IDR needs additional sets
        large.push(0xaa);
        assert_eq!(f.to_annex_b(&large).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert!(record_size(usize::MAX,1).is_err());
    }
}
