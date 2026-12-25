//! Bounded Annex-B Main/High CABAC closed GOP I/P/non-reference B decode.
//! Caller timestamps determine display order; up to two non-reference B pictures between anchors (Wave67 additionally negotiates up to four). Wave68 adds a separately negotiated implicit weighted-bipred mode (P remains unweighted). Wave69 separately negotiates combined explicit weighted P and implicit B.
use crate::video::{copy_tight, VideoShape};
use fm_core::codec::{PullOutcome, SubmitStatus};
use fm_core::layout::PixelId;
use fm_core::packet::{PacketFlags, PacketHeader};
use fm_core::params::{FrameRate, MediaParams, ProfileId, CodingHints};
use fm_core::provider::{CatalogBuilder, DecodeFactory, Direction, Factory, OpenConfig, Support};
use fm_core::registry::{Availability, Capability, MediaKind, Operation, Provider};
use fm_core::session::{CodecBackend, DecodeBackend};
use fm_core::{
    Epoch, ErrorKind, Frame, MediaError, MemoryBudget, Packet, Result, SharedBytes, StreamId,
    TimeBase, Timestamp,
};
const MAX_PACKET: usize = 512 * 1024;
pub const MAX_FRAMES: usize = 32;
fn unsupported(m: &'static str) -> MediaError {
    MediaError::new(ErrorKind::Unsupported, m)
}
fn internal(m: &'static str) -> MediaError {
    MediaError::new(ErrorKind::Internal, m)
}
fn limit(m: &'static str) -> MediaError {
    MediaError::new(ErrorKind::ResourceLimit, m)
}
fn state(m: &'static str) -> MediaError {
    MediaError::new(ErrorKind::InvalidState, m)
}
fn clock() -> TimeBase {
    TimeBase::new(1, 25).expect("fixed positive clock")
}
fn profile(s: VideoShape) -> bool {
    s.format == PixelId::Yuv420p8
        && (16..=320).contains(&s.width)
        && (16..=240).contains(&s.height)
        && s.width % 2 == 0
        && s.height % 2 == 0
}
fn shape_for(c: &OpenConfig, gap:u8, implicit:bool, weighted_p:bool, pyramid:bool, sliding:bool, normal:bool) -> Option<(VideoShape,u32)> {
    let s = c.stream();
    if c.direction() != Direction::Decode
        || c.threads() != 1
        || c.options().is_some()
        || s.kind() != MediaKind::Video
        || s.codec_name() != "h264"
        || s.time_base() != Some(clock())
        || s.extradata().is_some()
        || s.codec_tag().is_some()
        || !s.metadata().is_empty()
        || !s.side_data().is_empty()
    {
        return None;
    }
    let p = s.params()?;
    let profile_id=match &p.coding.profile { Some(ProfileId::Named(n)) if n==label(77,gap,implicit,weighted_p,pyramid,sliding,normal)=>77,Some(ProfileId::Named(n)) if n==label(100,gap,implicit,weighted_p,pyramid,sliding,normal)=>100,_=>return None };
    if p.coding.level.is_some() || p.coding.bitrate_bps.is_some() { return None; }
    let MediaParams::Video(v) = &p.media else {
        return None;
    };
    if v.nominal_fps != FrameRate::new(25, 1).ok() {
        return None;
    }
    let z = v.coded?;
    let shape = VideoShape {
        width: z.width,
        height: z.height,
        format: v.pixel_id?,
    };
    (profile(shape)&&(!sliding||(shape.width<=128&&shape.height<=128&&shape.width%16==0&&shape.height%16==0))).then_some((shape,profile_id))
}
fn bad(s: &'static str) -> MediaError {
    MediaError::new(ErrorKind::InvalidData, s)
}
struct Bits {
    raw: Vec<u8>,
    n: usize,
}
impl Bits {
    fn new(nal: &[u8]) -> Result<Self> {
        let mut raw = Vec::new();
        let mut zeros = 0;
        for (i, &v) in nal.iter().enumerate() {
            if zeros == 2 {
                if v <= 2 {
                    return Err(bad("unescaped AVC delimiter"));
                }
                if v == 3 {
                    if nal.get(i + 1).is_none_or(|&b| b > 3) {
                        return Err(bad("invalid AVC emulation prevention"));
                    }
                    zeros = 0;
                    continue;
                }
            }
            zeros = if v == 0 { zeros + 1 } else { 0 };
            raw.push(v);
        }
        Ok(Self { raw, n: 0 })
    }
    fn read(&mut self, n: usize) -> Result<u32> {
        if n > 32 || self.n + n > self.raw.len() * 8 {
            return Err(bad("truncated AVC syntax"));
        }
        let v = (self.n..self.n + n).fold(0, |v, i| {
            v << 1 | u32::from((self.raw[i / 8] >> (7 - i % 8)) & 1)
        });
        self.n += n;
        Ok(v)
    }
    fn ue(&mut self) -> Result<u32> {
        let mut z = 0;
        while self.read(1)? == 0 {
            z += 1;
            if z > 20 {
                return Err(unsupported("AVC syntax prefix exceeds limit"));
            }
        }
        Ok((1 << z) - 1 + self.read(z)?)
    }
}
impl Bits {
    fn se(&mut self) -> Result<i32> {
        let v = self.ue()? as i32;
        Ok(if v % 2 == 1 { (v + 1) / 2 } else { -v / 2 })
    }
    fn trailing(&mut self) -> Result<()> {
        if self.read(1)? != 1
            || self.read((8 - self.n % 8) % 8)? != 0
            || self.n != self.raw.len() * 8
        {
            return Err(bad("PPS trailing syntax"));
        }
        Ok(())
    }
}
#[derive(Copy, Clone, PartialEq, Eq)]
struct Params {
    sps: u32,
    pps: u32,
    fb: usize,
    pb: usize,
    qp: i32,
    filter: bool,
    profile_id: u32,
}
fn sps(b: &mut Bits, shape: VideoShape,pyramid:bool, sliding:bool, normal:bool) -> Result<(u32, usize, usize, u32, u32)> {
    let profile = b.read(8)?;
    let constraints = b.read(8)?;
    let level = b.read(8)?;
    if !matches!(profile,77|100) || constraints & 3 != 0 || level == 0 || level > 31 {
        return Err(unsupported("AVC profile/level unsupported"));
    }
    let id = b.ue()?;
    if profile==100 && (b.ue()?!=1 || b.ue()?!=0 || b.ue()?!=0 || b.read(1)?!=0 || b.read(1)?!=0){return Err(unsupported("High requires 8-bit 4:2:0 and no custom scaling matrices"));}
    let log_frame = b.ue()?;
    let poc = b.ue()?;
    if id > 31 || log_frame > 12 {
        return Err(bad("AVC SPS id/frame bits"));
    }
    let pb = if poc == 0 {
        let n = b.ue()?;
        if n > 12 {
            return Err(bad("AVC POC bits"));
        }
        (n + 4) as usize
    } else {
        return Err(unsupported("AVC POC type"));
    };
    let refs=b.ue()?;
    if refs != if normal{4}else if pyramid{3}else{2} || b.read(1)? != 0 {
        return Err(unsupported("AVC reference profile"));
    }
    let w = b.ue()? + 1;
    let h = b.ue()? + 1;
    if w * 16 != shape.width.next_multiple_of(16) || h * 16 != shape.height.next_multiple_of(16) || b.read(1)? != 1 {
        return Err(unsupported("AVC coded geometry or field picture"));
    }
    b.read(1)?;
    let actual=if b.read(1)?!=0 {

        let (left,right,top,bottom)=(b.ue()?,b.ue()?,b.ue()?,b.ue()?);
        if left!=0||top!=0||right>=8||bottom>=8{return Err(unsupported("AVC crop window"));}
        (w*16-right*2,h*16-bottom*2)
    }else{(w*16,h*16)};
    if actual!=(shape.width,shape.height){return Err(unsupported("AVC display geometry mismatch"));}
    // Reject display/colour changes; timing remains caller-owned.
    if b.read(1)? != 0 {
        if sliding{return Err(unsupported("AVC sliding pyramid profile has no VUI"));}
        if b.read(1)? != 0 && b.read(8)? != 1 {
            return Err(unsupported("AVC non-square SAR"));
        }
        if b.read(1)? != 0 {
            return Err(unsupported("AVC overscan"));
        }
        if b.read(1)? != 0 {
            return Err(unsupported("AVC explicit signal/color metadata"));
        }
        if b.read(1)? != 0 {
            return Err(unsupported("AVC explicit chroma locations"));
        }
        // VUI clock is not used to invent packet timestamps.
        if b.read(1)? != 0 {
            let units = b.read(32)?;
            let scale = b.read(32)?;
            if units == 0 || u64::from(units) * 50 != u64::from(scale) {
                return Err(unsupported("VUI clock not 25fps"));
            }
            b.read(1)?;
        }
        if b.read(1)? != 0 || b.read(1)? != 0 {
            return Err(unsupported("AVC HRD timing"));
        }
        if b.read(1)? != 0 {
            return Err(unsupported("AVC picture structure timing"));
        }
        if b.read(1)? != 0 {
            b.read(1)?;
            for _ in 0..4 {
                if b.ue()? > 16 {
                    return Err(unsupported("AVC bitstream restriction"));
                }
            }
            if !matches!(b.ue()?,1|2) || b.ue()? != if pyramid{4}else{refs} {
                return Err(unsupported("AVC reorder or DPB restriction"));
            }
        }
    }
    // Validate SPS trailing bits, to avoid silently admitting another syntax.
    if b.read(1)? != 1 || b.read((8 - b.n % 8) % 8)? != 0 || b.n != b.raw.len() * 8 {
        return Err(bad("AVC SPS trailing bits"));
    }
    Ok((id, (log_frame + 4) as usize, pb, profile, refs))
}
fn pps(b: &mut Bits, s: (u32, usize, usize, u32, u32), implicit:bool, weighted_p:bool, sliding:bool) -> Result<Params> {
    let id = b.ue()?;
    if id > 255
        || b.ue()? != s.0
        || b.read(1)? != 1
        || b.read(1)? != 0
        || b.ue()? != 0
    {
        return Err(unsupported("AVC entropy mode, parameter set or FMO"));
    }
    let default_minus1 = b.ue()?;
    if default_minus1 != if sliding{2}else{0} || b.ue()? != 0 {
        return Err(unsupported("AVC default references"));
    }
    let weighted=b.read(1)?!=0;
    if weighted!=weighted_p||b.read(2)?!=if implicit {2}else{0}{return Err(unsupported("AVC B prediction mode differs from descriptor"));}
    let qp = 26 + b.se()?;
    if !(0..=51).contains(&qp) || b.se()? != 0 || !(-12..=12).contains(&b.se()?) {
        return Err(bad("PPS initial QP"));
    }
    let filter = b.read(1)? != 0;
    b.read(1)?;
    if b.read(1)? != 0 {
        return Err(unsupported("redundant slices"));
    }
    if s.3==100 {
        let remain=b.raw.len()*8-b.n;
        if !(remain<=8 && (b.n..b.raw.len()*8).all(|i| ((b.raw[i/8]>>(7-i%8))&1)==u8::from(i==b.n))){
            b.read(1)?;
            if b.read(1)?!=0 || !(-12..=12).contains(&b.se()?){return Err(unsupported("High PPS scaling list or offset"));}
        }
    }
    b.trailing()?;
    Ok(Params {
        sps: s.0,
        pps: id,
        fb: s.1,
        pb: s.2,
        qp,
        filter,
        profile_id:s.3,
    })
}

#[derive(Copy,Clone,Debug,Eq,PartialEq)]
enum Kind { Idr, P, B, RefB }
#[derive(Copy,Clone)]
struct Picture { kind:Kind, params:Params, frame:u32, poc:u32, l0_reordered:bool, mmco:Option<u32>,mmco_pair:bool,active_l0:u8 }
// Exactly one active L0 entry. Validate the complete explicit P weight
// table before the codec sees it. Implicit B has no slice weight table.
fn p_weight_table(b:&mut Bits)->Result<()> {
    if b.ue()?>7||b.ue()?>7{return Err(bad("AVC weighted P denominator"));}
    fn pair(b:&mut Bits)->Result<()> {
        if !(-128..=127).contains(&b.se()?)||!(-128..=127).contains(&b.se()?){
            return Err(bad("AVC weighted P coefficient"));
        }Ok(())
    }
    if b.read(1)?!=0{pair(b)?;}
    if b.read(1)?!=0{pair(b)?;pair(b)?;}
    Ok(())
}
fn inspect(shape:VideoShape, expected_profile:u32, bytes:&[u8], prev:Option<Params>, allow_temporal_direct:bool, implicit:bool, weighted_p:bool, pyramid:bool, sliding:bool, normal:bool)->Result<Picture>{
    if bytes.is_empty()||bytes.len()>MAX_PACKET {return Err(limit("AVC B AU extent"));}
    let (mut at,mut s,mut p,mut sei,mut result)=(0,None,None,false,None);
    while at<bytes.len(){
        let prefix=if bytes[at..].starts_with(&[0,0,0,1]){4}else if bytes[at..].starts_with(&[0,0,1]){3}else{return Err(bad("AVC B NAL alignment"));};
        let off=at+prefix;
        let hdr=*bytes.get(off).ok_or_else(||bad("empty AVC B NAL"))?;
        let mut end=bytes[off+1..].windows(3).position(|w|w==[0,0,1]).map_or(bytes.len(),|i|off+1+i);
        if end<bytes.len()&&end>off+1&&bytes[end-1]==0{end-=1;}
        if end<=off+1||hdr&128!=0||result.is_some(){return Err(bad("AVC B NAL extent or multiple slices"));}
        let mut b=Bits::new(&bytes[off+1..end])?;
        at=end;
        match hdr&31 {
            7 if s.is_none()&&p.is_none()&&hdr&96!=0=>{
                let q=sps(&mut b,shape,pyramid,sliding,normal)?;
                if q.3!=expected_profile{return Err(unsupported("AVC B profile differs from descriptor"));}
                s=Some(q);
            }
            8 if s.is_some()&&p.is_none()&&hdr&96!=0=>{p=Some(pps(&mut b,s.unwrap(),implicit,weighted_p,sliding)?);}
            6 if p.is_some()&&!sei&&hdr&96==0=>{
                if b.raw.first()!=Some(&5){return Err(unsupported("AVC B SEI type"));}
                let (mut pos,mut n)=(1usize,0usize);
                loop{
                    let v=*b.raw.get(pos).ok_or_else(||bad("AVC B SEI extent"))?;
                    pos+=1;
                    n=n.checked_add(v as usize).ok_or_else(||limit("AVC B SEI size"))?;
                    if v!=255{break;}
                }
                if n<16||b.raw.get(pos+n..)!=Some(&[128][..]){return Err(bad("AVC B SEI payload"));}
                sei=true;
            }
            t@(1|5)=>{
                let reference=hdr&96!=0;
                let params=if t==5{p.ok_or_else(||unsupported("AVC B IDR requires SPS/PPS"))?}else{
                    if s.is_some(){return Err(unsupported("AVC B in-band config outside IDR"));}
                    prev.ok_or_else(||bad("AVC B missing reference config"))?
                };
                if b.ue()?!=0{return Err(unsupported("AVC B single first slice required"));}
                let ty=b.ue()?;
                if ty>9{return Err(bad("AVC B slice type"));}
                let kind=match (t,ty%5,reference){(5,2,true)=>Kind::Idr,(1,0,true)=>Kind::P,(1,1,false)=>Kind::B,(1,1,true) if pyramid=>Kind::RefB,_=>return Err(unsupported("AVC B requires IDR, reference P or non-reference B"))};
                if b.ue()?!=params.pps{return Err(bad("AVC B PPS id"));}
                let frame=b.read(params.fb)?;
                if kind==Kind::Idr&&b.ue()?>65535{return Err(bad("AVC B IDR id"));}
                let poc=b.read(params.pb)?;
                if matches!(kind,Kind::B|Kind::RefB)&&b.read(1)?!=1&&(!allow_temporal_direct||(normal&&weighted_p&&kind==Kind::B)){return Err(unsupported("AVC B spatial direct only"));}
                let mut l0_reordered=false;let mut mmco=None;let mut mmco_pair=false;let mut active_l0=0;
                if kind!=Kind::Idr {
                    let override_refs=b.read(1)?!=0;
                    let cap=if sliding&&kind==Kind::P{3}else{1};
                    let l0=if override_refs{b.ue()?.checked_add(1).ok_or_else(||bad("AVC reference count overflow"))?}else{if sliding{3}else{1}};
                    if l0==0||l0>cap||sliding&&!override_refs{return Err(unsupported("AVC bounded active L0 references"));}
                    if matches!(kind,Kind::B|Kind::RefB)&&override_refs&&b.ue()?!=0{return Err(unsupported("AVC B one active L1 reference"));}
                    active_l0=l0 as u8;
                    if b.read(1)?!=0 {
                        if !pyramid||sliding||kind!=Kind::P||b.ue()?!=0||b.ue()?!=1||b.ue()?!=3{return Err(unsupported("AVC strict pyramid L0 modification"));}
                        l0_reordered=true;
                    }
                    if matches!(kind,Kind::B|Kind::RefB)&&b.read(1)?!=0{return Err(unsupported("AVC B L1 modification"));}
                }
                if kind==Kind::P&&weighted_p{p_weight_table(&mut b)?;}
                if kind==Kind::Idr {
                    if b.read(1)?!=0||b.read(1)?!=0{return Err(unsupported("AVC B IDR marking"));}
                }else if matches!(kind,Kind::P|Kind::RefB)&&b.read(1)?!=0{
                    if !pyramid||sliding||b.ue()?!=1{return Err(unsupported("AVC B adaptive marking"));}
                    let diff=b.ue()?;
                    if normal {
                        if kind==Kind::RefB {
                            if !matches!(diff,3|4)||b.ue()?!=1||b.ue()?!=1||b.ue()?!=0{return Err(unsupported("AVC normal pyramid exact two short-term MMCO1 operations"));}
                            mmco_pair=true;
                        }else if kind!=Kind::P||diff!=3||b.ue()?!=0{return Err(unsupported("AVC normal pyramid terminal P short-term MMCO1"));}
                    }else if !matches!((kind,diff),(Kind::P,0)|(Kind::RefB,3|4))||b.ue()?!=0{return Err(unsupported("AVC strict pyramid MMCO"));}
                    mmco=Some(diff);
                }
                if kind!=Kind::Idr&&b.ue()?>2{return Err(bad("AVC B CABAC init"));}
                if !(0..=51).contains(&(params.qp+b.se()?)){return Err(bad("AVC B slice QP"));}
                if params.filter {
                    let d=b.ue()?;
                    if d>2{return Err(bad("AVC B deblock idc"));}
                    if d!=1&&(!(-6..=6).contains(&b.se()?)||!(-6..=6).contains(&b.se()?)){return Err(bad("AVC B deblock offsets"));}
                }
                result=Some(Picture{kind,params,frame,poc,l0_reordered,mmco,mmco_pair,active_l0});
            }
            _=>return Err(unsupported("AVC B NAL type/order")),
        }
    }
    result.ok_or_else(||bad("AVC B missing coded picture"))
}

#[derive(Copy,Clone,Debug)]
struct Timing {
    next_pts:Option<i64>, next_dts:Option<i64>, gop_pts:i64, last_ref:u32, held:u8, max_gap:u8, pyramid:bool, sliding:bool, normal:bool, retained:u8, previous_bref:bool, seen_bref:u8, partial_pyramid:bool,
}
impl Default for Timing {
    fn default()->Self {Self{next_pts:None,next_dts:None,gop_pts:0,last_ref:0,held:0,max_gap:2,pyramid:false,sliding:false,normal:false,retained:0,previous_bref:false,seen_bref:0,partial_pyramid:false}}
}
#[derive(Copy,Clone,Debug,PartialEq,Eq)]
enum Emit { Single, Hold, Pair }
impl Timing {
    // Preflight a whole picture and caller clock, no state changes until the
    // dependency reconstructs correctly. B pictures fill the held anchor gap in presentation order.
    fn admit(self,pic:Picture,pts:i64,dts:i64)->Result<(Self,Emit,i32)> {
        if self.next_dts.is_some_and(|x|x!=dts){return Err(unsupported("AVC B nonconsecutive DTS"));}
        let next_dts=dts.checked_add(1).ok_or_else(||bad("AVC B DTS overflow"))?;
        let next=self.next_pts.unwrap_or(pts);
        let mut after=self;
        let emit=match pic.kind {
            Kind::Idr=>{
                if self.held!=0||pts!=next||pic.frame!=0||pic.poc!=0{return Err(bad("AVC B IDR not at closed GOP boundary"));}
                if self.sliding&&self.next_pts.is_some()&&pts.checked_sub(self.gop_pts)!=Some(7){return Err(bad("AVC sliding pyramid requires completed GOP7"));}
                after.gop_pts=pts;after.last_ref=0;after.retained=1;after.previous_bref=false;after.seen_bref=0;after.partial_pyramid=false;Emit::Single
            }
            Kind::P=>{
                if self.next_pts.is_none()||self.held!=0||pic.frame!=(self.last_ref+1)%(1<<pic.params.fb){return Err(bad("AVC B reference continuity"));}
                if self.sliding&&(pic.active_l0!=self.retained||pts.checked_sub(next)!=Some(2)){return Err(bad("AVC sliding pyramid P active refs/GOP schedule"));}
                if self.pyramid&&!self.sliding&&(self.partial_pyramid||pic.l0_reordered!=self.previous_bref||pic.mmco!=if self.normal{if self.seen_bref>=2&&pts.checked_sub(next)==Some(1){Some(3)}else{None}}else{self.previous_bref.then_some(0)}){return Err(bad("AVC strict pyramid P must retain anchor and remove reference B"));}
                after.previous_bref=false;
                if self.pyramid{after.partial_pyramid=pts.checked_sub(next)!=Some(2);}
                after.last_ref=pic.frame;after.retained=(self.retained+1).min(3);
                if pts==next{Emit::Single}else if pts.checked_sub(next).is_some_and(|gap| (1..=i64::from(self.max_gap)).contains(&gap)){after.held=(pts-next) as u8;Emit::Hold}else{return Err(unsupported("AVC B exceeds negotiated presentation gap"));}
            }
            Kind::RefB=>{
                if !self.pyramid||self.held!=2||pts!=next||pic.frame!=(self.last_ref+1)%(1<<pic.params.fb)||pic.mmco_pair!=(self.normal&&self.seen_bref>0)||pic.mmco!=if self.sliding{None}else{match self.seen_bref{0=>None,1=>Some(3),_=>Some(4)}}{return Err(bad("AVC strict pyramid requires first B as reference with exact short-term marking"));}
                after.last_ref=pic.frame;after.retained=(self.retained+1).min(3);after.previous_bref=true;after.seen_bref+=1;after.held=1;Emit::Single
            }
            Kind::B=>{
                if (self.pyramid&&self.held==2)||self.held==0||pts!=next||pic.frame!=(self.last_ref+1)%(1<<pic.params.fb){return Err(bad("AVC B missing or inconsistent reference pair"));}
                if self.held>1{after.held-=1;Emit::Single}else{Emit::Pair}
            }
        };
        let rank=pts.checked_sub(after.gop_pts).filter(|r|(0..MAX_FRAMES as i64).contains(r)).ok_or_else(||bad("AVC B PTS outside GOP"))?;
        if self.sliding&&rank>=7{return Err(bad("AVC sliding pyramid GOP7 bound"));}
        let poc=(rank*2) as i32;
        if pic.poc!=poc as u32%(1<<pic.params.pb){return Err(bad("AVC B PTS contradicts POC"));}
        after.next_dts=Some(next_dts);
        match emit {
            Emit::Single=>{after.next_pts=Some(next.checked_add(1).ok_or_else(||bad("AVC B PTS overflow"))?);}
            Emit::Hold=>{}
            Emit::Pair=>{after.held=0;after.next_pts=Some(next.checked_add(2).ok_or_else(||bad("AVC B PTS overflow"))?);}
        }
        Ok((after,emit,poc))
    }
}
fn label(profile:u16,gap:u8, implicit:bool, weighted_p:bool, pyramid:bool, sliding:bool, normal:bool)->&'static str {
    if normal {return match (profile,gap,implicit,weighted_p,pyramid,sliding){(77,2,false,false,true,false)=>"main-cabac-bpyramid-normal",(100,2,false,false,true,false)=>"high-cabac-bpyramid-normal",(77,2,true,true,true,false)=>"main-cabac-bpyramid-normal-weighted-pb",(100,2,true,true,true,false)=>"high-cabac-bpyramid-normal-weighted-pb",_=>"invalid"}}
    if sliding {return match (profile,gap,implicit,weighted_p,pyramid){(77,2,true,false,true)=>"main-cabac-bpyramid-sliding-gop7",(100,2,true,false,true)=>"high-cabac-bpyramid-sliding-gop7",_=>"invalid"}}
    if pyramid {return match (profile,gap,implicit,weighted_p){(77,2,false,false)=>"main-cabac-bpyramid-strict",(100,2,false,false)=>"high-cabac-bpyramid-strict",_=>"invalid"}}
    if weighted_p {return match (profile,gap,implicit){(77,4,true)=>"main-cabac-b4-weighted-pb",(100,4,true)=>"high-cabac-b4-weighted-pb",_=>"invalid"}}
    if implicit {return match (profile,gap){(77,4)=>"main-cabac-b4-implicit",(100,4)=>"high-cabac-b4-implicit",_=>"invalid"}}
    match (profile,gap) {(77,2)=>"main-cabac-b2",(100,2)=>"high-cabac-b2",(77,4)=>"main-cabac-b4",(100,4)=>"high-cabac-b4",_=>"invalid"}
}
fn id(gap:u8, implicit:bool, weighted_p:bool, pyramid:bool, sliding:bool, normal:bool)->&'static str {if normal {if implicit&&weighted_p {"rusty_h264.h264.b-pyramid-normal-dpb4-weighted-pb.decode"}else{"rusty_h264.h264.b-pyramid-normal-dpb4.decode"}} else if sliding {"rusty_h264.h264.b-pyramid-sliding-gop7.decode"} else if pyramid {"rusty_h264.h264.b-pyramid-strict.decode"} else if weighted_p {"rusty_h264.h264.b4-weighted-pb.decode"} else if implicit {"rusty_h264.h264.b4-implicit-weight.decode"} else if gap==4 {"rusty_h264.h264.b4-reorder.decode"} else {"rusty_h264.h264.b2-reorder.decode"}}
struct FactoryImpl(MemoryBudget,u8,bool,bool,bool,bool,bool);
struct Session {
    shape:VideoShape, profile:u32, implicit:bool, weighted_p:bool, budget:MemoryBudget, decoder:rusty_h264::Decoder,
    params:Option<Params>, clock:Timing, identity:Option<(StreamId,Epoch)>, sent:usize,
    held:Option<Frame>, pending:std::collections::VecDeque<Frame>, end:bool, failed:bool,
}
impl Session {
    fn new(shape:VideoShape,profile:u32,budget:MemoryBudget)->Self {
        Self{shape,profile,implicit:false,weighted_p:false,budget,decoder:rusty_h264::Decoder::new(),params:None,clock:Timing::default(),identity:None,sent:0,held:None,pending:Default::default(),end:false,failed:false}
    }
}
impl DecodeFactory for FactoryImpl {
    fn probe(&self,c:&OpenConfig)->Result<Support>{Ok(if shape_for(c,self.1,self.2,self.3,self.4,self.5,self.6).is_some(){Support::Supported}else{Support::Unsupported})}
    fn open(&self,c:&OpenConfig)->Result<Box<DecodeBackend>>{
        let (shape,profile)=shape_for(c,self.1,self.2,self.3,self.4,self.5,self.6).ok_or_else(||unsupported("AVC B config"))?;
        let mut session=Session::new(shape,profile,self.0.clone());session.clock.max_gap=self.1;session.implicit=self.2;session.weighted_p=self.3;session.clock.pyramid=self.4;session.clock.sliding=self.5;session.clock.normal=self.6;Ok(Box::new(session))
    }
}
impl CodecBackend<Packet,Frame> for Session {
    fn submit(&mut self,p:&Packet)->Result<SubmitStatus>{
        if self.end||self.failed{return Err(state("closed or failed AVC B session"));}
        if !self.pending.is_empty(){return Ok(SubmitStatus::NeedOutput);}
        if self.sent>=MAX_FRAMES{return Err(limit("AVC B frame cap"));}
        let pts=p.pts().ok_or_else(||unsupported("AVC B requires PTS"))?;
        let dts=p.dts().ok_or_else(||unsupported("AVC B requires DTS"))?;
        if pts.base()!=clock()||dts.base()!=clock()||p.duration()!=Some(Timestamp::new(1,clock()))||p.flags().discard||p.flags().corrupt||!p.metadata().is_empty()||!p.side_data().is_empty()||self.identity.is_some_and(|id|id!=(p.stream(),p.epoch())){
            return Err(unsupported("AVC B packet timing/stream/metadata"));
        }
        let input=p.payload().as_slice();
        let coded=VideoShape{width:self.shape.width.next_multiple_of(16),height:self.shape.height.next_multiple_of(16),..self.shape};
        let need=2*input.len().min(MAX_PACKET)+(if self.clock.normal{32}else if self.clock.pyramid{24}else{16})*coded.bytes()?+65536;
        if need>self.budget.limit().saturating_sub(self.budget.used()){return Err(limit("AVC B scratch/output budget"));}
        let pic=inspect(self.shape,self.profile,input,self.params,(self.clock.max_gap==4||(self.clock.normal&&self.implicit&&self.weighted_p)),self.implicit,self.weighted_p,self.clock.pyramid,self.clock.sliding,self.clock.normal)?;
        if p.flags().key!=(pic.kind==Kind::Idr){return Err(bad("AVC B key flag"));}
        let (timing,emit,poc)=self.clock.admit(pic,pts.ticks(),dts.ticks())?;
        self.failed=true;
        if pic.kind==Kind::Idr{self.decoder=rusty_h264::Decoder::new();}
        let f=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||self.decoder.decode(input)))
            .map_err(|_|bad("AVC B decoder panic"))?.map_err(|_|bad("AVC B reconstruction failed"))?.ok_or_else(||bad("AVC B incomplete picture"))?;
        let shape=self.shape;
        let y=shape.width as usize*shape.height as usize;
        if self.decoder.last_poc()!=poc||f.width as u32!=shape.width||f.height as u32!=shape.height||f.y.len()!=y||f.u.len()!=y/4||f.v.len()!=y/4{return Err(bad("AVC B reconstruction POC/geometry mismatch"));}
        let mut out=Vec::with_capacity(shape.bytes()?);
        out.extend_from_slice(&f.y);out.extend_from_slice(&f.u);out.extend_from_slice(&f.v);
        let frame=crate::video::canonical_frame(shape,"h264",p.stream(),p.epoch(),Some(pts),p.duration(),SharedBytes::copy_from_slice(&self.budget,&out)?)?;
        self.decoder.recycle_frame(f);
        match emit{
            Emit::Single=>self.pending.push_back(frame),
            Emit::Hold=>self.held=Some(frame),
            Emit::Pair=>{self.pending.push_back(frame);self.pending.push_back(self.held.take().ok_or_else(||internal("AVC B held frame absent"))?);}
        }
        self.params=Some(pic.params);self.clock=timing;self.identity=Some((p.stream(),p.epoch()));self.sent+=1;self.failed=false;
        Ok(SubmitStatus::Accepted)
    }
    fn receive(&mut self)->Result<PullOutcome<Frame>>{
        if self.failed{return Err(state("AVC B session failed"));}
        Ok(match self.pending.pop_front(){Some(f)=>PullOutcome::Item(f),None if self.end=>PullOutcome::Eof,None=>PullOutcome::NeedInput})
    }
    fn finish(&mut self)->Result<()>{
        if self.failed||self.end{return Err(state("closed AVC B session"));}
        if self.held.is_some(){return Err(bad("AVC B incomplete presentation gap"));}
        if self.clock.sliding&&self.clock.next_pts.and_then(|p|p.checked_sub(self.clock.gop_pts))!=Some(7){return Err(bad("AVC sliding pyramid incomplete GOP7"));}
        self.end=true;Ok(())
    }
    fn discard(&mut self,_:Epoch)->Result<()>{let gap=self.clock.max_gap;let implicit=self.implicit;let weighted_p=self.weighted_p;let pyramid=self.clock.pyramid;let sliding=self.clock.sliding;let normal=self.clock.normal;*self=Session::new(self.shape,self.profile,self.budget.clone());self.clock.max_gap=gap;self.implicit=implicit;self.weighted_p=weighted_p;self.clock.pyramid=pyramid;self.clock.sliding=sliding;self.clock.normal=normal;Ok(())}
}
pub fn register(b:&mut CatalogBuilder,budget:&MemoryBudget)->Result<()>{
    for (gap,implicit,weighted_p,pyramid,sliding,normal) in [(2,false,false,false,false,false),(4,false,false,false,false,false),(4,true,false,false,false,false),(4,true,true,false,false,false),(2,false,false,true,false,false),(2,true,false,true,true,false),(2,false,false,true,false,true),(2,true,true,true,false,true)] { b.register(Capability::new(id(gap,implicit,weighted_p,pyramid,sliding,normal).into(),"h264".into(),vec![],MediaKind::Video,Operation::Decode,Provider::NativeRust,"0.17.4".into(),1,Availability::DeclaredAvailable)?,Factory::Decode(Box::new(FactoryImpl(budget.clone(),gap,implicit,weighted_p,pyramid,sliding,normal))))?; }
    Ok(())
}
fn fixture_config(shape:VideoShape,profile:u16,gap:u8, implicit:bool, weighted_p:bool, pyramid:bool, sliding:bool, normal:bool)->Result<OpenConfig>{
    use fm_core::params::{CodecParams,CodedSize,VideoParams};
    use fm_core::provider::BackendPolicy;
    use fm_core::stream::StreamOptions;
    OpenConfig::new(fm_core::StreamDesc::new(StreamId(0),Epoch(0),MediaKind::Video,"h264",StreamOptions{
        time_base:Some(clock()),params:Some(CodecParams{media:MediaParams::Video(VideoParams{coded:Some(CodedSize{width:shape.width,height:shape.height}),pixel_id:Some(shape.format),nominal_fps:FrameRate::new(25,1).ok()}),coding:CodingHints{profile:Some(ProfileId::Named(label(profile,gap,implicit,weighted_p,pyramid,sliding,normal).into())),..Default::default()}}),..Default::default()
    })?,Direction::Decode,BackendPolicy::Exact(Provider::NativeRust),1)
}
/// Per decode-order packet record: PTS i64, DTS i64, key byte, u32 AU length,
/// all big-endian. Output records: presentation PTS i64 + tight I420 frame.
pub fn fixture_decode(w:u32,h:u32,profile:u16,count:usize,input:&[u8])->Result<Vec<u8>>{fixture_decode_gap(w,h,profile,count,input,2)}
pub fn fixture_decode_gap(w:u32,h:u32,profile:u16,count:usize,input:&[u8],gap:u8)->Result<Vec<u8>>{fixture_decode_weight(w,h,profile,count,input,gap,false)}
pub fn fixture_decode_weight(w:u32,h:u32,profile:u16,count:usize,input:&[u8],gap:u8, implicit:bool)->Result<Vec<u8>>{fixture_decode_weighted_pb(w,h,profile,count,input,gap,implicit,false)}
pub fn fixture_decode_weighted_pb(w:u32,h:u32,profile:u16,count:usize,input:&[u8],gap:u8, implicit:bool, weighted_p:bool)->Result<Vec<u8>>{fixture_decode_strict(w,h,profile,count,input,gap,implicit,weighted_p,false)}
pub fn fixture_decode_strict(w:u32,h:u32,profile:u16,count:usize,input:&[u8],gap:u8, implicit:bool, weighted_p:bool,pyramid:bool)->Result<Vec<u8>>{fixture_decode_pyramid(w,h,profile,count,input,gap,implicit,weighted_p,pyramid,false)}
pub fn fixture_decode_pyramid(w:u32,h:u32,profile:u16,count:usize,input:&[u8],gap:u8, implicit:bool, weighted_p:bool,pyramid:bool, sliding:bool)->Result<Vec<u8>>{fixture_decode_normal(w,h,profile,count,input,gap,implicit,weighted_p,pyramid,sliding,false)}
pub fn fixture_decode_normal(w:u32,h:u32,profile:u16,count:usize,mut input:&[u8],gap:u8, implicit:bool, weighted_p:bool,pyramid:bool, sliding:bool, normal:bool)->Result<Vec<u8>>{
    use fm_core::codec::{Decoder as _,PushOutcome};
    use fm_core::provider::Instance;
    let shape=VideoShape{width:w,height:h,format:PixelId::Yuv420p8};
    if (normal&&(!pyramid||sliding||gap!=2||implicit!=weighted_p))||(sliding&&(!pyramid||gap!=2||!implicit||weighted_p||count%7!=0))||(!normal&&!sliding&&((pyramid&&(gap!=2||implicit||weighted_p))||(weighted_p&&!implicit)||(implicit&&gap!=4)))||!matches!(gap,2|4)||!matches!(profile,77|100)||!self::profile(shape)||!(1..=MAX_FRAMES).contains(&count){return Err(unsupported("AVC B fixture profile/shape/count"));}
    let budget=MemoryBudget::new(16*1024*1024);
    let cat=crate::catalog(&budget)?;
    let c=fixture_config(shape,profile,gap,implicit,weighted_p,pyramid,sliding,normal)?;
    let selected=cat.select(&c)?;
    if selected.capability().id()!=id(gap,implicit,weighted_p,pyramid,sliding,normal){return Err(internal("wrong AVC B provider"));}
    let Instance::Decode(mut dec)=selected.open()?.instance else{return Err(internal("missing AVC B decoder"));};
    let mut out=Vec::new();
    let mut frames=0usize;
    let mut append=|f:Frame|->Result<()>{
        let pts=f.pts().ok_or_else(||internal("AVC B lost PTS"))?;
        if f.duration()!=Some(Timestamp::new(1,clock()))||pts.base()!=clock(){return Err(internal("AVC B output clock"));}
        let Frame::Video(v)=f else{return Err(internal("AVC B non-video frame"));};
        out.extend_from_slice(&pts.ticks().to_be_bytes());out.extend_from_slice(&copy_tight(&v,shape)?);
        frames+=1;Ok(())
    };
    for _ in 0..count {
        let header=input.get(..21).ok_or_else(||bad("AVC B fixture packet header"))?;
        let pts=i64::from_be_bytes(header[..8].try_into().unwrap());
        let dts=i64::from_be_bytes(header[8..16].try_into().unwrap());
        let key=match header[16]{0=>false,1=>true,_=>return Err(bad("AVC B fixture key flag"))};
        let n=u32::from_be_bytes(header[17..21].try_into().unwrap())as usize;
        if n>MAX_PACKET{return Err(limit("AVC B fixture AU size"));}
        let au=input.get(21..21+n).ok_or_else(||bad("AVC B fixture AU extent"))?;
        input=&input[21+n..];
        let packet=Packet::new(StreamId(0),Epoch(0),SharedBytes::copy_from_slice(&budget,au)?,PacketHeader{
            pts:Some(Timestamp::new(pts,clock())),dts:Some(Timestamp::new(dts,clock())),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()
        },Default::default())?;
        if !matches!(dec.push(packet).map_err(|e|e.error)?,PushOutcome::Accepted){return Err(internal("AVC B unexpected backpressure"));}
        loop{match dec.pull()?{PullOutcome::Item(f)=>append(f)?,PullOutcome::NeedInput=>break,PullOutcome::Eof=>return Err(internal("AVC B premature EOF"))}}
    }
    if !input.is_empty(){return Err(bad("AVC B fixture trailing bytes"));}
    dec.finish()?;
    loop{match dec.pull()?{PullOutcome::Item(f)=>append(f)?,PullOutcome::Eof=>break,PullOutcome::NeedInput=>return Err(internal("AVC B drain requested input"))}}
    if frames!=count{return Err(bad("AVC B output frame count"));}
    Ok(out)
}

#[cfg(test)]
mod tests{
    use super::*;
    fn pic(kind:Kind,frame:u32,poc:u32)->Picture { Picture{kind,frame,poc,l0_reordered:false,mmco:None,mmco_pair:false,active_l0:1,params:Params{sps:0,pps:0,fb:4,pb:4,qp:26,filter:true,profile_id:77}} }
    #[test]
    fn weighted_normal_pyramid_is_separate_provider_and_reset_contract(){
        let shape=VideoShape{width:32,height:32,format:PixelId::Yuv420p8};
        let cfg=fixture_config(shape,100,2,true,true,true,false,true).unwrap();
        let budget=MemoryBudget::new(8<<20);
        assert!(shape_for(&cfg,2,false,false,true,false,true).is_none());
        let cat=crate::catalog(&budget).unwrap();
        assert_eq!(cat.select(&cfg).unwrap().capability().id(),id(2,true,true,true,false,true));
        let mut d=Session::new(shape,100,budget);
        d.clock.pyramid=true;d.clock.normal=true;d.implicit=true;d.weighted_p=true;
        d.discard(Epoch(1)).unwrap();assert!(d.clock.normal&&d.clock.pyramid&&d.implicit&&d.weighted_p);
    }
    #[test]
    fn normal_pyramid_requires_paired_short_term_mmco(){
        let t=Timing{pyramid:true,normal:true,..Default::default()};
        let(t,_,_)=t.admit(pic(Kind::Idr,0,0),0,-2).unwrap();
        let(t,_,_)=t.admit(pic(Kind::P,1,6),3,-1).unwrap();
        let(t,_,_)=t.admit(pic(Kind::RefB,2,2),1,0).unwrap();
        let(t,_,_)=t.admit(pic(Kind::B,3,4),2,1).unwrap();
        let mut p=pic(Kind::P,3,12);p.l0_reordered=true;
        let(t,_,_)=t.admit(p,6,2).unwrap();
        let mut b=pic(Kind::RefB,4,8);b.mmco=Some(3);
        assert!(t.admit(b,4,3).is_err());
        b.mmco_pair=true;
        let(t,_,_)=t.admit(b,4,3).unwrap();
        let(t,_,_)=t.admit(pic(Kind::B,5,10),5,4).unwrap();
        let mut p=pic(Kind::P,5,0);p.l0_reordered=true; // POC lsb wraps at 16 in this unit fixture.
        assert!(t.admit(p,8,5).is_err());p.mmco=Some(3);
        assert!(t.admit(p,8,5).is_ok());
    }
    #[test]
    fn sliding_pyramid_admits_exact_retained_reference_count(){
        let t=Timing{pyramid:true,sliding:true,..Default::default()};
        let(t,_,_)=t.admit(pic(Kind::Idr,0,0),0,-1).unwrap();
        let mut p=pic(Kind::P,1,6);p.active_l0=2;
        assert!(t.admit(p,3,0).is_err());p.active_l0=1;
        let(t,_,_)=t.admit(p,3,0).unwrap();
        let(t,_,_)=t.admit(pic(Kind::RefB,2,2),1,1).unwrap();
        let(t,_,_)=t.admit(pic(Kind::B,3,4),2,2).unwrap();
        let mut p=pic(Kind::P,3,12);assert!(t.admit(p,6,3).is_err());
        p.active_l0=3;let(t,_,_)=t.admit(p,6,3).unwrap();
        let(t,_,_)=t.admit(pic(Kind::RefB,4,8),4,4).unwrap();
        let(t,_,_)=t.admit(pic(Kind::B,5,10),5,5).unwrap();
        assert_eq!(t.next_pts,Some(7));
        assert!(t.admit(pic(Kind::Idr,0,0),6,6).is_err());
        assert!(t.admit(pic(Kind::Idr,0,0),7,6).is_ok());
    }
    #[test]
    fn strict_pyramid_reorder_mmco_sequence(){
        let t=Timing{pyramid:true,..Default::default()};
        let(t,_,_)=t.admit(pic(Kind::Idr,0,0),0,-2).unwrap();
        let(t,e,_)=t.admit(pic(Kind::P,1,6),3,-1).unwrap();assert_eq!(e,Emit::Hold);
        assert!(t.admit(pic(Kind::B,2,2),1,0).is_err());
        let(t,e,_)=t.admit(pic(Kind::RefB,2,2),1,0).unwrap();assert_eq!(e,Emit::Single);
        let(t,e,_)=t.admit(pic(Kind::B,3,4),2,1).unwrap();assert_eq!(e,Emit::Pair);
        let mut p=pic(Kind::P,3,12);assert!(t.admit(p,6,2).is_err());
        p.l0_reordered=true;p.mmco=Some(0);
        let(t,e,_)=t.admit(p,6,2).unwrap();assert_eq!(e,Emit::Hold);
        let mut b=pic(Kind::RefB,4,8);assert!(t.admit(b,4,3).is_err());
        b.mmco=Some(3);
        let(t,e,_)=t.admit(b,4,3).unwrap();assert_eq!(e,Emit::Single);
        let(t,e,_)=t.admit(pic(Kind::B,5,10),5,4).unwrap();assert_eq!(e,Emit::Pair);
        assert_eq!(t.next_pts,Some(7));
    }
    #[test]
    fn combined_weighted_pb_contract_and_malformed_table(){
        let shape=VideoShape{width:32,height:32,format:PixelId::Yuv420p8};
        let cfg=fixture_config(shape,77,4,true,true,false,false,false).unwrap();
        let budget=MemoryBudget::new(8<<20);
        assert!(shape_for(&cfg,4,true,false,false,false,false).is_none());
        assert_eq!(shape_for(&cfg,4,true,true,false,false,false).unwrap().1,77);
        let cat=crate::catalog(&budget).unwrap();
        assert_eq!(cat.select(&cfg).unwrap().capability().id(),id(4,true,true,false,false,false));
        let mut d=Session::new(shape,77,budget);
        d.clock.max_gap=4;d.implicit=true;d.weighted_p=true;
        d.discard(Epoch(1)).unwrap();assert!(d.implicit&&d.weighted_p);
        // ue(0), ue(0), luma_flag=0, chroma_flag=0.
        assert!(p_weight_table(&mut Bits{raw:vec![0xc0],n:0}).is_ok());
        // ue(8) exceeds maximum denominator 7.
        assert!(p_weight_table(&mut Bits{raw:vec![0x12],n:0}).is_err());
        assert!(p_weight_table(&mut Bits{raw:vec![],n:0}).is_err());
    }
    #[test]
    fn implicit_weighted_b4_negotiated_and_preserved_on_reset(){
        let shape=VideoShape{width:32,height:32,format:PixelId::Yuv420p8};
        let cfg=fixture_config(shape,77,4,true,false,false,false,false).unwrap();
        let budget=MemoryBudget::new(8<<20);
        assert!(shape_for(&cfg,4,false,false,false,false,false).is_none());
        assert!(shape_for(&cfg,2,false,false,false,false,false).is_none());
        assert_eq!(shape_for(&cfg,4,true,false,false,false,false).unwrap().1,77);
        let cat=crate::catalog(&budget).unwrap();
        assert_eq!(cat.select(&cfg).unwrap().capability().id(),id(4,true,false,false,false,false));
        let mut d=Session::new(shape,77,budget);
        d.clock.max_gap=4;d.implicit=true;
        d.discard(Epoch(1)).unwrap();
        assert_eq!(d.clock.max_gap,4);assert!(d.implicit);
    }
    #[test]
    fn four_nonreference_b_pictures_share_one_held_anchor(){
        let t=Timing{max_gap:4,..Default::default()};
        let(t,_,_)=t.admit(pic(Kind::Idr,0,0),0,-1).unwrap();
        assert!(t.admit(pic(Kind::P,1,12),6,0).is_err());
        let(mut t,e,_)=t.admit(pic(Kind::P,1,10),5,0).unwrap();
        assert_eq!(e,Emit::Hold);
        for rank in 1..=4 {
            let(next,e,_)=t.admit(pic(Kind::B,2,2*rank),i64::from(rank),i64::from(rank)).unwrap();
            assert_eq!(e,if rank==4{Emit::Pair}else{Emit::Single});
            assert_eq!(next.held,4-rank as u8);
            t=next;
        }
        assert_eq!(t.next_pts,Some(6));
    }
    #[test]
    fn two_b_gap_progress_and_reject(){
        let (t,_,_)=Timing::default().admit(pic(Kind::Idr,0,0),-3,-4).unwrap();
        assert!(t.admit(pic(Kind::P,1,8),1,-3).is_err());
        let (t,e,_)=t.admit(pic(Kind::P,1,6),0,-3).unwrap();assert_eq!(e,Emit::Hold);
        assert!(t.admit(pic(Kind::B,2,4),-1,-2).is_err());
        let (t,e,_)=t.admit(pic(Kind::B,2,2),-2,-2).unwrap();assert_eq!(e,Emit::Single);
        assert!(t.admit(pic(Kind::Idr,0,0),-1,-1).is_err());
        let (t,e,_)=t.admit(pic(Kind::B,2,4),-1,-1).unwrap();assert_eq!(e,Emit::Pair);
        assert_eq!(t.next_pts,Some(1));assert_eq!(t.next_dts,Some(0));
    }
    #[test]
    fn caller_clock_decode_and_display_order(){
        let t=Timing::default();
        let (t,e,_)=t.admit(pic(Kind::Idr,0,0),-2,-3).unwrap();assert_eq!(e,Emit::Single);
        let (t,e,_)=t.admit(pic(Kind::P,1,4),0,-2).unwrap();assert_eq!(e,Emit::Hold);
        assert!(t.admit(pic(Kind::P,2,8),2,-1).is_err());
        assert!(t.admit(pic(Kind::B,2,2),-1,0).is_err()); // DTS gap
        assert!(t.admit(pic(Kind::B,2,4),-1,-1).is_err()); // POC disagreement
        let (t,e,_)=t.admit(pic(Kind::B,2,2),-1,-1).unwrap();assert_eq!(e,Emit::Pair);
        let (t,e,_)=t.admit(pic(Kind::P,2,6),1,0).unwrap();assert_eq!(e,Emit::Single);
        assert_eq!(t.next_pts,Some(2));assert_eq!(t.next_dts,Some(1));
        assert!(t.admit(pic(Kind::Idr,0,0),3,1).is_err());
    }
    #[test]
    fn actual_b_session_hold_pair_backpressure_drain_reset(){
        // Independently generated x264 Main/CABAC, 32x32 black, one B,
        // spatial direct, no weighted prediction; user-data SEI stripped.
        let hex=|s:&str|s.as_bytes().chunks_exact(2).map(|p|u8::from_str_radix(std::str::from_utf8(p).unwrap(),16).unwrap()).collect::<Vec<_>>();
        let a=hex("00000001674d401ff64b6022000003000200000300641e3062700000000168ee0f2c8000000165888400cffef6ecbe053614c8509679c717c1");
        let p=hex("00000001419a28215ffe56");
        let b=hex("00000001019e4510af5ac1");
        let budget=MemoryBudget::new(8<<20);
        let mk=|au:&[u8],pts,dts,key,epoch|Packet::new(StreamId(3),Epoch(epoch),SharedBytes::copy_from_slice(&budget,au).unwrap(),PacketHeader{pts:Some(Timestamp::new(pts,clock())),dts:Some(Timestamp::new(dts,clock())),duration:Some(Timestamp::new(1,clock())),flags:PacketFlags{key,..Default::default()},..Default::default()},Default::default()).unwrap();
        let mut d=Session::new(VideoShape{width:32,height:32,format:PixelId::Yuv420p8},77,budget.clone());
        let idr=mk(&a,0,-1,true,1);let pred=mk(&p,2,0,false,1);let bid=mk(&b,1,1,false,1);
        assert!(d.submit(&bid).is_err());
        assert_eq!(d.submit(&idr).unwrap(),SubmitStatus::Accepted);
        assert_eq!(d.submit(&pred).unwrap(),SubmitStatus::NeedOutput);
        let take=|d:&mut Session|{let PullOutcome::Item(frame)=d.receive().unwrap()else{panic!("missing frame")};frame.pts().unwrap().ticks()};
        assert_eq!(take(&mut d),0);
        assert_eq!(d.submit(&pred).unwrap(),SubmitStatus::Accepted);
        assert!(matches!(d.receive().unwrap(),PullOutcome::NeedInput));
        assert!(d.finish().is_err()); // missing B never emitted out of order
        assert_eq!(d.submit(&bid).unwrap(),SubmitStatus::Accepted);
        assert_eq!(d.submit(&idr).unwrap(),SubmitStatus::NeedOutput);
        assert_eq!(take(&mut d),1);
        assert_eq!(d.submit(&idr).unwrap(),SubmitStatus::NeedOutput);
        assert_eq!(take(&mut d),2);
        d.finish().unwrap();assert!(matches!(d.receive().unwrap(),PullOutcome::Eof));
        assert!(d.submit(&idr).is_err());
        d.discard(Epoch(2)).unwrap();
        assert_eq!(d.submit(&mk(&a,0,-1,true,2)).unwrap(),SubmitStatus::Accepted);
        assert_eq!(take(&mut d),0);
    }
    #[test]
    fn poc_wrap_and_idr_continuity(){
        let (mut t,_,_)=Timing::default().admit(pic(Kind::Idr,0,0),0,-1).unwrap();
        let mut dts=0;
        for i in 1..=10 {
            let frame=i;
            let (n,e,poc)=t.admit(pic(Kind::P,frame,(4*i)%16),i64::from(2*i),dts).unwrap();
            assert_eq!(e,Emit::Hold);assert_eq!(poc,(4*i)as i32);dts+=1;
            let (n,e,poc)=n.admit(pic(Kind::B,frame+1,(4*i-2)%16),i64::from(2*i-1),dts).unwrap();
            assert_eq!(e,Emit::Pair);assert_eq!(poc,(4*i-2)as i32);dts+=1;t=n;
        }
        assert_eq!(t.admit(pic(Kind::Idr,0,0),21,dts).unwrap().2,0);
    }
}
