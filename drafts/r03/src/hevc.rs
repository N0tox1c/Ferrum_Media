//! Native hvcC → Annex-B framing for a narrow HEVC Main profile; not a video
//! decoder or full HEVC syntax validator. One linked VPS/SPS/PPS triple,
//! base layer, temporal ID zero, independent single-slice AUs. Parameter-set
//! and slice prefixes are inspected, while coded picture bytes stay opaque.
//! Accept optional leading AUD and opaque prefix user_data_unregistered SEI.
//! Explicitly reject parameter changes, multiple slices/pictures, dependent
//! SEI, extension NALs, and unsupported configuration arrays. Call once per
//! complete AU: every IRAP reestablishes the parameter sets independently.
use crate::MAX_CODED_VIDEO_BYTES;
use fm_core::{ErrorKind, MediaError, Result};

const PREFIX:&[u8]=&[0,0,0,1];
const CONFIG_LIMIT:usize=1<<20;
const NAL_LIMIT:usize=4096;

fn bad(m:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidData,m)}
fn limited(m:&'static str)->MediaError {MediaError::new(ErrorKind::ResourceLimit,m)}
fn unsupported(m:&'static str)->MediaError {MediaError::new(ErrorKind::Unsupported,m)}

struct Cursor<'a>(&'a [u8]);
impl<'a> Cursor<'a> {
    fn take(&mut self,n:usize)->Result<&'a [u8]> {
        let (a,b)=self.0.split_at_checked(n).ok_or_else(||bad("truncated HEVC record"))?;
        self.0=b;Ok(a)
    }
    fn number(&mut self,n:usize)->Result<usize>{
        let v=self.take(n)?.iter().fold(0u32,|a,&b|(a<<8)|u32::from(b));
        usize::try_from(v).map_err(|_|limited("HEVC size exceeds host index"))
    }
    fn nal(&mut self,w:usize)->Result<&'a [u8]> {
        let len=self.number(w)?;
        if len<3{return Err(bad("HEVC NAL has no header/body"));}
        self.take(len)
    }
}

fn nal_type(n:&[u8])->Result<u8>{
    if n.len()<3 || n[0]&128!=0 || n[1]&7==0 {return Err(bad("invalid HEVC NAL header"));}
    if n[0]&1!=0 || n[1]>>3!=0 || n[1]&7!=1 {return Err(unsupported("layered/temporal HEVC NAL"));}
    let kind=(n[0]>>1)&63;
    let mut zeros=0u8;
    for i in 2..n.len() {
        let b=n[i];
        if zeros==2 {
            match b {
                0..=2=>return Err(bad("unescaped delimiter inside HEVC NAL")),
                3=>{
                    match n.get(i+1) {
                        Some(&next) if next>3 =>return Err(bad("invalid HEVC emulation prevention")),
                        None if kind>31 =>return Err(bad("terminal HEVC emulation prevention")),
                        _=>(),
                    }
                    zeros=0;continue;
                }
                _=>(),
            }
        }
        zeros=if b==0 {zeros+1} else {0};
    }
    Ok(kind)
}

// Called only after nal_type has checked the complete EBSP. Removing EPBs
// here never changes the original bytes copied into the elementary stream.
fn rbsp(n:&[u8])->impl Iterator<Item=u8>+'_ {
    let mut zeros=0u8;
    n[2..].iter().copied().filter(move |&b|{
        if zeros==2 && b==3 {zeros=0;false} else {
            zeros=if b==0 {zeros+1} else {0};true
        }
    })
}
struct Bits<I>{bytes:I,cur:u8,left:u8}
impl<I:Iterator<Item=u8>> Bits<I>{
    fn new(bytes:I)->Self{Self{bytes,cur:0,left:0}}
    fn bit(&mut self)->Result<u32>{
        if self.left==0 {self.cur=self.bytes.next().ok_or_else(||bad("truncated HEVC prefix field"))?;self.left=8;}
        self.left-=1;Ok(u32::from((self.cur>>self.left)&1))
    }
    fn bits(&mut self,width:u8)->Result<u32>{
        let mut v=0;
        for _ in 0..width{v=(v<<1)|self.bit()?;}
        Ok(v)
    }
    fn ue(&mut self,max:u32)->Result<u32>{
        let mut k=0;
        while self.bit()?==0 {k+=1;if k>31{return Err(bad("HEVC Exp-Golomb exceeds bound"));}}
        let v=(1u32<<k)-1+self.bits(k)?;
        if v>max{return Err(bad("HEVC field exceeds allowed range"));}Ok(v)
    }
    fn ptl(&mut self,expected:&[u8])->Result<()>{
        for &val in expected {
            if self.bits(8)?!=u32::from(val){return Err(unsupported("parameter-set profile/tier/level disagrees with hvcC"));}
        }
        Ok(())
    }
}

fn vps(n:&[u8],ptl:&[u8])->Result<u32>{
    let mut b=Bits::new(rbsp(n));
    let id=b.bits(4)?;
    if b.bits(2)?!=3 || b.bits(6)?!=0 || b.bits(3)?!=0 || b.bit()?!=1 {
        return Err(unsupported("HEVC VPS is not single layer and temporally nested"));
    }
    if b.bits(16)?!=0xffff{return Err(bad("HEVC VPS reserved bits"));}
    b.ptl(ptl)?;Ok(id)
}
fn sps(n:&[u8],ptl:&[u8],vps_id:u32)->Result<u32>{
    let mut b=Bits::new(rbsp(n));
    if b.bits(4)?!=vps_id{return Err(bad("SPS refers to absent VPS"));}
    if b.bits(3)?!=0 || b.bit()?!=1{return Err(unsupported("HEVC SPS temporal sublayers"));}
    b.ptl(ptl)?;
    let id=b.ue(15)?;
    if b.ue(3)?!=1{return Err(unsupported("HEVC SPS not 4:2:0"));}
    let w=b.ue(u32::MAX-1)?;let h=b.ue(u32::MAX-1)?;
    if w==0 || h==0{return Err(bad("empty HEVC coded picture"));}
    if b.bit()?!=0 {
        let x=u64::from(b.ue(u32::MAX-1)?)+u64::from(b.ue(u32::MAX-1)?);
        let y=u64::from(b.ue(u32::MAX-1)?)+u64::from(b.ue(u32::MAX-1)?);
        if 2*x>=u64::from(w) || 2*y>=u64::from(h){return Err(bad("HEVC conformance window excludes whole picture"));}
    }
    if b.ue(8)?!=0 || b.ue(8)?!=0 {return Err(unsupported("HEVC SPS not 8-bit"));}
    Ok(id)
}
fn pps(n:&[u8],sps_id:u32)->Result<u32>{
    let mut b=Bits::new(rbsp(n));let id=b.ue(63)?;
    if b.ue(15)?!=sps_id{return Err(bad("PPS refers to absent SPS"));}Ok(id)
}

// An SEI message with parameter-set dependent semantics cannot safely be
// left ahead of the generated parameter sets. Only opaque UUID data allowed.
fn user_sei(n:&[u8])->Result<()>{
    let mut bytes=rbsp(n);let mut count=0;
    loop {
        let typ=bytes.next().ok_or_else(||bad("HEVC SEI lacks trailing bits"))?;
        if typ==0x80 {
            if count!=0 && bytes.next().is_none(){return Ok(());}
            return Err(bad("invalid HEVC SEI termination"));
        }
        if typ!=5{return Err(unsupported("only HEVC UUID prefix SEI is supported"));}
        if count==NAL_LIMIT{return Err(limited("too many HEVC SEI messages"));}count+=1;
        let mut size=0usize;
        loop {
            let b=bytes.next().ok_or_else(||bad("truncated HEVC SEI length"))?;
            size=size.checked_add(usize::from(b)).filter(|&v|v<=n.len()).ok_or_else(||bad("invalid HEVC SEI size"))?;
            if b!=255{break;}
        }
        if size<16{return Err(bad("HEVC user-data SEI lacks UUID"));}
        for _ in 0..size {bytes.next().ok_or_else(||bad("truncated HEVC SEI payload"))?;}
    }
}

fn reserve(v:&mut Vec<u8>,n:usize)->Result<()>{
    v.try_reserve_exact(n).map_err(|_|limited("HEVC allocation failed"))
}
#[derive(Debug)]
pub struct Hvcc { width:usize,sets:[Vec<u8>;3],pps_id:u32 }
impl Hvcc {
    pub fn parse(input:&[u8])->Result<Self>{
        if input.len()>CONFIG_LIMIT{return Err(limited("hvcC exceeds 1 MiB"));}
        let mut c=Cursor(input);let h=c.take(23)?;
        if h[0]!=1{return Err(unsupported("hvcC version"));}
        if h[1]!=1{return Err(unsupported("requires HEVC Main profile, main tier"));}
        if h[13]&0xf0!=0xf0 || h[15]&0xfc!=0xfc || h[16]&0xfc!=0xfc
            || h[17]&0xf8!=0xf8 || h[18]&0xf8!=0xf8{return Err(bad("invalid hvcC reserved fields"));}
        if h[16]&3!=1 || h[17]&7!=0 || h[18]&7!=0{return Err(unsupported("requires HEVC 8-bit 4:2:0"));}
        if (h[21]>>3)&7!=1 || h[21]&4==0{return Err(unsupported("requires one temporally nested HEVC layer"));}
        let width=usize::from((h[21]&3)+1);
        if width==3{return Err(bad("reserved three-byte HEVC length width"));}
        if h[22]!=3{return Err(unsupported("requires exactly one VPS/SPS/PPS array triple"));}
        let mut borrowed:[Option<&[u8]>;3]=[None;3];
        for _ in 0..h[22] {
            let head=c.number(1)? as u8;let kind=head&63;
            if head&0x40!=0{return Err(bad("reserved HEVC array bit"));}
            if !(32..=34).contains(&kind){return Err(unsupported("unexpected HEVC configuration array"));}
            if c.number(2)?!=1{return Err(unsupported("multiple or absent HEVC parameter sets"));}
            let n=c.nal(2)?;
            if nal_type(n)?!=kind{return Err(bad("HEVC array type and NAL disagree"));}
            if borrowed[usize::from(kind-32)].replace(n).is_some(){return Err(bad("duplicate HEVC configuration array"));}
        }
        if !c.0.is_empty(){return Err(bad("trailing hvcC data"));}
        let [Some(v),Some(s),Some(p)]=borrowed else {return Err(bad("missing HEVC parameter set"));};
        let profile=&h[1..13];
        let vid=vps(v,profile)?;let sid=sps(s,profile,vid)?;let pps_id=pps(p,sid)?;
        let mut sets=[Vec::new(),Vec::new(),Vec::new()];
        for (out,bytes) in sets.iter_mut().zip([v,s,p]){reserve(out,bytes.len())?;out.extend_from_slice(bytes);}
        Ok(Self{width,sets,pps_id})
    }

    /// Convert one AU transactionally. Start codes have canonical length
    /// four; NAL bodies and existing order are not normalized or rewritten.
    pub fn to_annex_b(&self,sample:&[u8])->Result<Vec<u8>>{
        if sample.len()>MAX_CODED_VIDEO_BYTES{return Err(limited("HEVC sample exceeds coded limit"));}
        let mut c=Cursor(sample);let mut count=0;let mut scan=Scan::default();let mut size=0;
        while !c.0.is_empty(){
            if count==NAL_LIMIT{return Err(limited("too many HEVC NALs in AU"));}
            let n=c.nal(self.width)?;scan.observe(self,n,count)?;count+=1;size=add_size(size,n.len())?;
        }
        let irap=scan.irap.ok_or_else(||unsupported("no HEVC coded slice in AU"))?;
        if irap{for (i,set) in self.sets.iter().enumerate(){if !scan.seen[i]{size=add_size(size,set.len())?;}}}
        let mut out=Vec::new();reserve(&mut out,size)?;
        let mut c=Cursor(sample);let mut sent=[false;3];
        while !c.0.is_empty(){
            let n=c.nal(self.width)?;let k=(n[0]>>1)&63;
            let before=if (32..=34).contains(&k){usize::from(k-32)}else if (16..=21).contains(&k){3}else{0};
            if irap {
                for (i,sent) in sent.iter_mut().enumerate().take(before) {
                    if !*sent && !scan.seen[i]{emit(&mut out,&self.sets[i]);*sent=true;}
                }
            }
            emit(&mut out,n);
        }
        debug_assert_eq!(size,out.len());Ok(out)
    }
}
fn emit(v:&mut Vec<u8>,n:&[u8]){v.extend_from_slice(PREFIX);v.extend_from_slice(n);}
fn add_size(a:usize,n:usize)->Result<usize>{
    a.checked_add(4).and_then(|b|b.checked_add(n)).filter(|&v|v<=MAX_CODED_VIDEO_BYTES)
        .ok_or_else(||limited("HEVC Annex B output exceeds coded limit"))
}
#[derive(Default)]
struct Scan { seen:[bool;3],irap:Option<bool> }
impl Scan {
    fn observe(&mut self,cfg:&Hvcc,n:&[u8],index:usize)->Result<()> {
        let k=nal_type(n)?;
        match k {
            35=>{
                if index!=0{return Err(unsupported("misplaced HEVC AUD or second AU"));}
                if n.len()!=3 || n[2]>>5>2 || n[2]&31!=16{return Err(bad("malformed HEVC AUD"));}
            }
            39 if self.irap.is_none()=>user_sei(n)?,
            32..=34=>{
                let i=usize::from(k-32);
                if self.irap.is_some() || self.seen[i..].iter().any(|&v|v) {
                    return Err(unsupported("repeated or misordered in-band HEVC configuration"));
                }
                if n!=cfg.sets[i]{return Err(unsupported("in-band HEVC configuration change"));}
                self.seen[i]=true;
            }
            0|1|6..=9|16..=21=>{
                if self.irap.is_some(){return Err(unsupported("multiple HEVC slices or pictures per sample"));}
                let mut b=Bits::new(rbsp(n));
                if b.bit()?==0{return Err(unsupported("HEVC sample starts mid-picture"));}
                let irap=(16..=21).contains(&k);
                if irap{b.bit()?;}
                if b.ue(63)?!=cfg.pps_id{return Err(unsupported("HEVC slice selects unconfigured PPS"));}
                self.irap=Some(irap);
            }
            _=>return Err(unsupported("HEVC NAL type or ordering outside basic profile")),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    // Parameter sets from an independently generated 64x64 Main stream.
    fn hex(s:&str)->Vec<u8>{
        (0..s.len()).step_by(2).map(|i|u8::from_str_radix(&s[i..i+2],16).unwrap()).collect()
    }
    fn triple()->[Vec<u8>;3] {[
        hex("40010c01ffff01600000030090000003000003001e928090"),
        hex("42010101600000030090000003000003001ea0208105964a924caf0168080000030008000003002840"),
        hex("4401c172b42240"),
    ]}
    fn config(w:u8)->Vec<u8>{
        let mut v=hex("0101600000009000000000001ef000fcfdf8f800000f03");
        v[21]=(v[21]&!3)|(w-1);
        for (i,n) in triple().iter().enumerate(){
            v.push(32+i as u8);v.extend_from_slice(&[0,1]);v.extend_from_slice(&(n.len() as u16).to_be_bytes());v.extend_from_slice(n);
        }
        v
    }
    const IDR:&[u8]=&[0x28,1,0xa0]; // first=1 no_output=0 pps_id=0
    const CRA:&[u8]=&[0x2a,1,0xa0];
    const P:&[u8]=&[2,1,0xc0]; // first=1 pps_id=0
    const AUD:&[u8]=&[70,1,0x10];
    const SEI:&[u8]=&[78,1,5,16,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,0x80];
    fn packet(w:usize,units:&[&[u8]])->Vec<u8>{
        let mut out=Vec::new();for n in units{out.extend_from_slice(&(n.len() as u32).to_be_bytes()[4-w..]);out.extend_from_slice(n);}out
    }
    fn annex(units:&[&[u8]])->Vec<u8>{let mut o=Vec::new();for n in units{emit(&mut o,n);}o}
    #[test]fn complete_irap_injects_only_missing_config_all_widths(){
        let [v,s,p]=triple();
        for w in [1,2,4] {
            let f=Hvcc::parse(&config(w)).unwrap();
            let check=|ins:&[&[u8]],outs:&[&[u8]]|assert_eq!(f.to_annex_b(&packet(w as usize,ins)).unwrap(),annex(outs));
            check(&[IDR],&[&v,&s,&p,IDR]);check(&[P],&[P]);
            check(&[AUD,SEI,CRA],&[AUD,SEI,&v,&s,&p,CRA]);
            check(&[&p,IDR],&[&v,&s,&p,IDR]);check(&[&v,&p,IDR],&[&v,&s,&p,IDR]);
            check(&[&s,IDR],&[&v,&s,&p,IDR]);check(&[&v,&s,&p,IDR],&[&v,&s,&p,IDR]);
        }
    }
    #[test]fn configuration_validation_links_sets_and_forbids_unknown_arrays(){
        let good=config(4);
        for end in 0..good.len(){assert!(Hvcc::parse(&good[..end]).is_err());}
        for (i,x) in [(0,2),(1,2),(13,0),(15,0),(16,0),(17,0),(18,0),(16,0xff),(17,0xf9),
            (21,14),(21,19),(21,11),(22,4),(23,0x60),(23,39),(25,2),(29,0),(28,0x42),(30,0x1c)] {
            let mut cfg=good.clone();cfg[i]=x;
            assert!(Hvcc::parse(&cfg).is_err(),"changed offset {i} to {x}");
        }
        // Keep the advertised VPS index consistent only within the VPS; the
        // SPS still references VPS 0. Likewise test a dangling PPS->SPS.
        let mut cfg=good.clone();cfg[30]^=0x10;assert!(Hvcc::parse(&cfg).is_err());
        let mut cfg=good.clone();let last=cfg.len()-5;cfg[last]=0xa1;
        assert!(Hvcc::parse(&cfg).is_err());
        let mut extra=good;extra.push(0);assert!(Hvcc::parse(&extra).is_err());
    }
    #[test]fn errors_are_atomic_and_unsupported_content_is_not_silently_removed(){
        let f=Hvcc::parse(&config(2)).unwrap();let [v,s,p]=triple();
        let mut changed=s.clone();*changed.last_mut().unwrap()^=1;
        for ins in [
            vec![AUD],vec![AUD,AUD,IDR],vec![IDR,IDR],vec![IDR,P],vec![P,SEI],
            vec![&p,&v,IDR],vec![&s,&s,IDR],vec![&changed,IDR],vec![IDR,&p],
            vec![&[0xa8,1,0xa0]],vec![&[0x28,0,0xa0]],vec![&[0x28,9,0xa0]],
            vec![&[0x28,2,0xa0]],vec![&[0x28,1,0x20]],vec![&[0x28,1,0x90]],
            vec![&[0x28,1,0xa0,0,0,1]],vec![&[0x28,1,0xa0,0,0,3,7]],
            vec![&[78,1,0,1,0x80,0x80],IDR],vec![&[78,1,5,1,0x80,0x80],IDR],
            vec![&[80,1,0x80],IDR],vec![IDR,&[80,1,0x80]],vec![&[70,1,0],P],
        ]{assert!(f.to_annex_b(&packet(2,&ins)).is_err(),"{ins:?}");}
        for malformed in [vec![],vec![0],vec![0,0],vec![0,2,40,1],vec![0,4,40,1,0xa0],
                          vec![0,3,40,1,0xa0,0],vec![0,3,40,1,0xa0,0,0]] {
            assert!(f.to_annex_b(&malformed).is_err());
        }
        assert_eq!(f.to_annex_b(&packet(2,&[IDR])).unwrap(),annex(&[&v,&s,&p,IDR]));
    }
    #[test]fn budgets_cover_configuration_nals_and_inserted_start_codes(){
        assert_eq!(Hvcc::parse(&vec![0;CONFIG_LIMIT+1]).unwrap_err().kind,ErrorKind::ResourceLimit);
        let f=Hvcc::parse(&config(4)).unwrap();
        assert_eq!(f.to_annex_b(&packet(4,&vec![SEI;NAL_LIMIT+1])).unwrap_err().kind,ErrorKind::ResourceLimit);
        let mut max=vec![0xaa;MAX_CODED_VIDEO_BYTES];
        let len=(max.len()-4) as u32;max[..4].copy_from_slice(&len.to_be_bytes());max[4..7].copy_from_slice(IDR);
        assert_eq!(f.to_annex_b(&max).unwrap_err().kind,ErrorKind::ResourceLimit); // IRAP needs sets
        max.push(0);assert_eq!(f.to_annex_b(&max).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
}
