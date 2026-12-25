//! Bounded RFC 1950 member containing RFC 1951 DEFLATE, for PNG scanlines.
//! One member, no preset dictionary. Padding bits in the last byte are inert;
//! extra whole bytes are not. Limit block count to cap per-block table work.
//! Encoder chooses one deterministic greedy fixed-code block or stored blocks.
//! No external compression runtime and no guarantee of optimal compression.
use fm_core::{ErrorKind, MediaError, Result};

const MAX_PLAIN:usize=crate::MAX_VIDEO_BYTES+4096; // one filter byte per scanline
const MAX_BLOCKS:usize=65_536;
const LB:[usize;29]=[3,4,5,6,7,8,9,10,11,13,15,17,19,23,27,31,35,43,51,59,67,83,99,115,131,163,195,227,258];
const LE:[u8;29]=[0,0,0,0,0,0,0,0,1,1,1,1,2,2,2,2,3,3,3,3,4,4,4,4,5,5,5,5,0];
const DB:[usize;30]=[1,2,3,4,5,7,9,13,17,25,33,49,65,97,129,193,257,385,513,769,1025,1537,2049,3073,4097,6145,8193,12289,16385,24577];
const DE:[u8;30]=[0,0,0,0,1,1,2,2,3,3,4,4,5,5,6,6,7,7,8,8,9,9,10,10,11,11,12,12,13,13];
const ORDER:[usize;19]=[16,17,18,0,8,7,9,6,10,5,11,4,12,3,13,2,14,1,15];
fn bad(s:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidData,s)}
fn limit(s:&'static str)->MediaError {MediaError::new(ErrorKind::ResourceLimit,s)}

fn adler(data:&[u8])->u32 {
    let (mut a,mut b)=(1u32,0u32);
    // 4096 additions of even the largest possible byte cannot overflow u32.
    for chunk in data.chunks(4096) {
        for &v in chunk {a+=u32::from(v);b+=a;}
        a%=65521;b%=65521;
    }
    (b<<16)|a
}

struct Bits<'a>{data:&'a [u8],pos:usize}
impl<'a> Bits<'a> {
    fn left(&self)->usize { self.data.len()*8-self.pos }
    fn peek(&self,n:u8)->Result<u16>{
        if self.left()<usize::from(n) {return Err(bad("truncated DEFLATE bit field"));}
        let byte=self.pos/8;
        let mut v=0u32;
        // n <= 16; a field starting in the middle of a byte needs at most 3.
        for i in 0..3 {
            if let Some(b)=self.data.get(byte+i) {v|=u32::from(*b)<<(8*i);}
        }
        Ok(((v>>(self.pos%8))&((1u32<<n)-1)) as u16)
    }
    fn get(&mut self,n:u8)->Result<u16> {
        let v=self.peek(n)?;self.pos+=usize::from(n);Ok(v)
    }
    fn align(&mut self){self.pos=self.pos.div_ceil(8)*8;}
    fn bytes(&mut self,n:usize)->Result<&'a [u8]>{
        let at=self.pos/8;
        let bytes=self.data.get(at..at+n).ok_or_else(||bad("truncated stored DEFLATE block"))?;
        self.pos+=n*8;Ok(bytes)
    }
}

#[derive(Clone,Copy,PartialEq,Eq)]
enum Alphabet{CodeLengths,Literals,Distances}
#[derive(Clone,Copy)]
struct Entry{sym:u16,width:u8}
struct Tree{
    // At most 288 symbols. The 9-bit primary table covers all fixed codes.
    fast:[Entry;512], counts:[u16;16], start:[u16;16], index:[u16;16],
    symbols:[u16;288], longest:u8,
}
impl Tree{
    fn new(lens:&[u8],kind:Alphabet)->Result<Self>{
        let mut t=Self{fast:[Entry{sym:0,width:0};512],counts:[0;16],start:[0;16],index:[0;16],
            symbols:[0;288],longest:0};
        for &n in lens{
            if n>15 {return Err(bad("DEFLATE code too long"));}
            if n!=0 {t.counts[usize::from(n)]+=1;t.longest=t.longest.max(n);}
        }
        if t.longest==0 {
            // RFC 1951 represents a literals-only block using one absent
            // distance code. It may never be used by a length symbol.
            if kind==Alphabet::Distances && lens.len()==1 {return Ok(t);}
            return Err(bad("empty DEFLATE code alphabet"));
        }
        let mut left=1i32;
        for i in 1..=15{
            left=left*2-i32::from(t.counts[i]);
            if left<0{return Err(bad("oversubscribed DEFLATE code tree"));}
            t.start[i]=(t.start[i-1]+t.counts[i-1])<<1;
            t.index[i]=t.index[i-1]+t.counts[i-1];
        }
        // Literal/distance singletons use one bit; the unused branch is invalid.
        if left!=0 && !(kind!=Alphabet::CodeLengths && t.longest==1 && t.counts[1]==1) {
            return Err(bad("incomplete DEFLATE code tree"));
        }
        let mut next=t.index;
        for (sym,&width) in lens.iter().enumerate(){
            if width==0{continue;}
            let n=usize::from(width);
            let j=next[n]; next[n]+=1;
            t.symbols[usize::from(j)]=sym as u16;
            if n<=9{
                let code=t.start[n]+j-t.index[n];
                let rev=usize::from(code.reverse_bits()>>(16-width));
                for at in (rev..512).step_by(1<<n) {t.fast[at]=Entry{sym:sym as u16,width};}
            }
        }
        Ok(t)
    }
    fn symbol(&self,b:&mut Bits<'_>)->Result<u16>{
        if b.left()>=9 {
            let e=self.fast[usize::from(b.peek(9)?)];
            if e.width!=0 {b.pos+=usize::from(e.width);return Ok(e.sym);}
        }
        let mut code=0u16;
        for n in 1..=usize::from(self.longest){
            code=(code<<1)|b.get(1)?;
            if let Some(delta)=code.checked_sub(self.start[n]){
                if delta<self.counts[n]{return Ok(self.symbols[usize::from(self.index[n]+delta)]);}
            }
        }
        Err(bad("invalid DEFLATE prefix"))
    }
}
fn fixed()->Result<(Tree,Tree)>{
    let mut l=[8;288];l[144..256].fill(9);l[256..280].fill(7);
    Ok((Tree::new(&l,Alphabet::Literals)?,Tree::new(&[5;32],Alphabet::Distances)?))
}
fn dynamic(b:&mut Bits<'_>)->Result<(Tree,Tree)>{
    let nl=usize::from(b.get(5)?)+257;
    let nd=usize::from(b.get(5)?)+1;
    let nc=usize::from(b.get(4)?)+4;
    if nl>286{return Err(bad("reserved DEFLATE literal count"));}
    let mut lc=[0u8;19];
    for &i in &ORDER[..nc]{lc[i]=b.get(3)? as u8;}
    let cl=Tree::new(&lc,Alphabet::CodeLengths)?;
    let total=nl+nd;let mut lens=[0u8;318];let mut i=0;
    while i<total{
        let sym=cl.symbol(b)?;
        let (value,n)=match sym {
            0..=15=>(sym as u8,1),
            16 if i!=0=>(lens[i-1],usize::from(b.get(2)?)+3),
            17=>(0,usize::from(b.get(3)?)+3),
            18=>(0,usize::from(b.get(7)?)+11),
            _=>return Err(bad("invalid DEFLATE length repeat")),
        };
        if n>total-i{return Err(bad("DEFLATE length repeat exceeds alphabet"));}
        lens[i..i+n].fill(value);i+=n;
    }
    if lens[256]==0{return Err(bad("DEFLATE alphabet lacks end-of-block"));}
    Ok((Tree::new(&lens[..nl],Alphabet::Literals)?,Tree::new(&lens[nl..total],Alphabet::Distances)?))
}
fn coded(b:&mut Bits<'_>,out:&mut Vec<u8>,n:usize,window:usize,l:&Tree,d:&Tree)->Result<()> {
    loop{
        let sym=l.symbol(b)?;
        match sym {
            0..=255=>{
                if out.len()==n{return Err(bad("DEFLATE literal exceeds expected output"));}
                out.push(sym as u8);
            }
            256=>return Ok(()),
            257..=285=>{
                let i=usize::from(sym-257);
                let len=LB[i]+usize::from(b.get(LE[i])?);
                let ds=usize::from(d.symbol(b)?);
                if ds>=DB.len(){return Err(bad("reserved DEFLATE distance symbol"));}
                let dist=DB[ds]+usize::from(b.get(DE[ds])?);
                if dist>out.len() || dist>window{return Err(bad("invalid DEFLATE backward distance"));}
                if len>n-out.len(){return Err(bad("DEFLATE match exceeds expected output"));}
                // Extend in chunks, doubling contiguous history on overlaps.
                let at=out.len()-dist;
                let mut remain=len;
                while remain!=0{
                    let step=remain.min(out.len()-at);
                    out.extend_from_within(at..at+step);remain-=step;
                }
            }
            _=>return Err(bad("reserved DEFLATE length symbol")),
        }
    }
}

/// Decompress exactly one zlib member. No prefix output is returned on errors.
pub fn inflate(input:&[u8],expected:usize)->Result<Vec<u8>> {
    inflate_member(input,expected,true)
}
/// Decompress one complete member of unknown plain length, bounded by the
/// caller's maximum. Header, window, block limit, Adler-32 and trailing-byte
/// validation are identical to the exact-length decoder.
pub fn inflate_bounded(input:&[u8],maximum:usize)->Result<Vec<u8>> {
    inflate_member(input,maximum,false)
}
fn inflate_member(input:&[u8],expected:usize,exact:bool)->Result<Vec<u8>> {
    if expected>MAX_PLAIN || input.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(limit("zlib input/output size limit"));}
    if input.len()<8{return Err(bad("truncated zlib member"));}
    let cmf=input[0];let flg=input[1];
    if cmf&15!=8 || cmf>>4>7 || u16::from_be_bytes([cmf,flg])%31!=0{return Err(bad("invalid zlib header"));}
    if flg&0x20!=0{return Err(MediaError::new(ErrorKind::Unsupported,"zlib preset dictionary unsupported"));}
    let window=1usize<<(8+(cmf>>4));let end=input.len()-4;
    let check=u32::from_be_bytes(input[end..].try_into().map_err(|_|bad("missing Adler-32"))?);
    let mut bits=Bits{data:&input[2..end],pos:0};
    let mut out=Vec::new();out.try_reserve_exact(expected).map_err(|_|limit("zlib output allocation"))?;
    let mut fixed_trees=None;
    for _ in 0..MAX_BLOCKS{
        let last=bits.get(1)?!=0;
        match bits.get(2)? {
            0=>{
                bits.align();let h=bits.bytes(4)?;
                let n=u16::from_le_bytes([h[0],h[1]]);
                if n!=!u16::from_le_bytes([h[2],h[3]]){return Err(bad("stored block length complement mismatch"));}
                let n=usize::from(n);
                if n>expected-out.len(){return Err(bad("stored block exceeds expected output"));}
                out.extend_from_slice(bits.bytes(n)?);
            }
            1=>{
                if fixed_trees.is_none(){fixed_trees=Some(fixed()?);}
                if let Some((l,d))=&fixed_trees{coded(&mut bits,&mut out,expected,window,l,d)?;}
            }
            2=>{let (l,d)=dynamic(&mut bits)?;coded(&mut bits,&mut out,expected,window,&l,&d)?;}
            _=>return Err(bad("reserved DEFLATE block type")),
        }
        if last{
            bits.align();
            if bits.left()!=0{return Err(bad("trailing bytes in DEFLATE member"));}
            if exact&&out.len()!=expected{return Err(bad("zlib output shorter than expected"));}
            if adler(&out)!=check{return Err(bad("zlib Adler-32 mismatch"));}
            return Ok(out);
        }
    }
    Err(limit("DEFLATE block count limit"))
}

/// Independent ZMBV keyframe uses a fresh zlib stream with Z_SYNC_FLUSH
/// boundary (empty non-final stored block), not an Adler-32 member trailer.
/// Strict exact output and no continuation history; no final block accepted.
pub fn inflate_sync(input:&[u8],expected:usize)->Result<Vec<u8>> {
    if expected>MAX_PLAIN||input.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(limit("zlib sync input/output size limit"));}
    if input.len()<7{return Err(bad("truncated zlib sync flush"));}
    let cmf=input[0];let flg=input[1];
    if cmf&15!=8||cmf>>4>7||u16::from_be_bytes([cmf,flg])%31!=0{return Err(bad("invalid zlib sync header"));}
    if flg&0x20!=0{return Err(MediaError::new(ErrorKind::Unsupported,"zlib sync dictionary unsupported"));}
    let window=1usize<<(8+(cmf>>4));let mut bits=Bits{data:&input[2..],pos:0};let mut out=Vec::new();out.try_reserve_exact(expected).map_err(|_|limit("zlib sync output allocation"))?;
    let mut fixed_trees=None;
    for _ in 0..MAX_BLOCKS{
        if bits.get(1)?!=0{return Err(bad("ZMBV sync stream contains final block"));}
        let empty=match bits.get(2)?{
            0=>{bits.align();let h=bits.bytes(4)?;let n=u16::from_le_bytes([h[0],h[1]]);if n!=!u16::from_le_bytes([h[2],h[3]]){return Err(bad("zlib sync stored complement mismatch"))}let n=usize::from(n);if n>expected-out.len(){return Err(bad("zlib sync output extent"))}out.extend_from_slice(bits.bytes(n)?);n==0},
            1=>{if fixed_trees.is_none(){fixed_trees=Some(fixed()?)}if let Some((l,d))=&fixed_trees{coded(&mut bits,&mut out,expected,window,l,d)?;}false},
            2=>{let(l,d)=dynamic(&mut bits)?;coded(&mut bits,&mut out,expected,window,&l,&d)?;false},
            _=>return Err(bad("reserved zlib sync DEFLATE block"))
        };
        if bits.left()==0{if !empty||out.len()!=expected{return Err(bad("zlib sync missing exact empty flush or output extent"))}return Ok(out)}
    }
    Err(limit("zlib sync block count limit"))
}
/// A continuation following an exact Z_SYNC_FLUSH boundary, with the
/// caller-supplied prior window tail (at most advertised window). There is
/// no zlib member header/trailer in a continuation. The bound is maximum
/// *new* bytes; a packet-specific parser checks exact resulting syntax.
pub(crate) fn inflate_sync_segment(input:&[u8],max_new:usize,window:usize,history:&[u8])->Result<Vec<u8>>{
    if max_new>MAX_PLAIN||input.len()>crate::MAX_CODED_VIDEO_BYTES||!(256..=32768).contains(&window)||!window.is_power_of_two()||history.len()>window{return Err(limit("zlib sync continuation bounds"))}
    if input.len()<5{return Err(bad("truncated zlib sync continuation"))}
    let cap=history.len().checked_add(max_new).ok_or_else(||limit("zlib continuation overflow"))?;
    let mut bits=Bits{data:input,pos:0};let mut out=Vec::new();out.try_reserve_exact(cap).map_err(|_|limit("zlib continuation allocation"))?;out.extend_from_slice(history);
    let mut fixed_trees=None;
    for _ in 0..MAX_BLOCKS{
        if bits.get(1)?!=0{return Err(bad("zlib continuation final block"))}
        let empty=match bits.get(2)?{
            0=>{bits.align();let h=bits.bytes(4)?;let n=u16::from_le_bytes([h[0],h[1]]);if n!=!u16::from_le_bytes([h[2],h[3]]){return Err(bad("zlib continuation stored complement"))}let n=usize::from(n);if n>cap-out.len(){return Err(bad("zlib continuation output limit"))}out.extend_from_slice(bits.bytes(n)?);n==0},
            1=>{if fixed_trees.is_none(){fixed_trees=Some(fixed()?)}if let Some((l,d))=&fixed_trees{coded(&mut bits,&mut out,cap,window,l,d)?;}false},
            2=>{let(l,d)=dynamic(&mut bits)?;coded(&mut bits,&mut out,cap,window,&l,&d)?;false},
            _=>return Err(bad("reserved zlib continuation block"))
        };
        if bits.left()==0{if !empty{return Err(bad("zlib continuation missing exact empty flush"))}return Ok(out.split_off(history.len()))}
    }
    Err(limit("zlib continuation block count limit"))
}
struct Put<'a>{out:&'a mut Vec<u8>,acc:u32,bits:u8,cap:usize}
impl Put<'_>{
    // On overflow abandon this non-final attempt; caller reuses the allocation
    // for the previously sized stored representation (never a second payload).
    fn field(&mut self,v:usize,n:u8)->bool{
        self.acc|=(v as u32)<<self.bits; self.bits+=n;
        while self.bits>=8{
            if self.out.len()>=self.cap{return false;}
            self.out.push(self.acc as u8);self.acc>>=8;self.bits-=8;
        }
        true
    }
    fn code(&mut self,code:u16,width:u8)->bool {self.field(usize::from(code.reverse_bits()>>(16-width)),width)}
    fn literal(&mut self,s:u16)->bool {
        let (c,n)=match s{0..=143=>(s+0x30,8),144..=255=>(s-144+0x190,9),256..=279=>(s-256,7),_=>(s-280+0xc0,8)};
        self.code(c,n)
    }
    fn pair(&mut self,len:usize,dist:usize)->bool{
        let li=LB.partition_point(|&b|b<=len)-1;
        let di=DB.partition_point(|&b|b<=dist)-1;
        self.literal(257+li as u16) && self.field(len-LB[li],LE[li]) &&
            self.code(di as u16,5) && self.field(dist-DB[di],DE[di])
    }
    fn finish(&mut self)->bool{
        if self.bits!=0{
            if self.out.len()>=self.cap{return false;}
            self.out.push(self.acc as u8);
        }
        true
    }
}
const SLOTS:usize=4096;
fn hash3(s:&[u8])->usize{
    let key=(u32::from(s[0])<<16)|(u32::from(s[1])<<8)|u32::from(s[2]);
    (key.wrapping_mul(0x9e3779b1)>>20) as usize
}
fn try_fixed(out:&mut Vec<u8>,input:&[u8],cap:usize)->bool{try_fixed_mode(out,input,cap,false)}
fn try_fixed_mode(out:&mut Vec<u8>,input:&[u8],cap:usize,sync:bool)->bool{
    let mut put=Put{out,acc:0,bits:0,cap};
    if !put.field(if sync{2}else{3},3){return false;} // BFINAL followed by fixed BTYPE
    let mut prev=[u32::MAX;SLOTS];let mut at=0;
    while at<input.len(){
        let mut len=0;let mut distance=0;
        if input.len()-at>=3 {
            let hash=hash3(&input[at..]);let old=prev[hash] as usize;
            if old<at && at-old<=32768 {
                let max=258.min(input.len()-at);
                while len<max && input[old+len]==input[at+len]{len+=1;}
                distance=at-old;
            }
        }
        let take=if len>=3{
            if !put.pair(len,distance){return false;}
            len
        }else{
            if !put.literal(u16::from(input[at])){return false;}
            1
        };
        // One candidate per hash, no match-chain traversal or input-sized map.
        for i in at..at+take{
            if input.len()-i>=3{prev[hash3(&input[i..])]=i as u32;}
        }
        at+=take;
    }
    if !put.literal(256){return false}if sync{put.field(0,3)&&put.finish()}else{put.finish()}
}
/// Emit one zlib member advertising a 32KiB window. Compressed bytes are not
/// expected to match another encoder. The member never exceeds stored size.
pub fn encode(input:&[u8])->Result<Vec<u8>> {
    if input.len()>MAX_PLAIN{return Err(limit("zlib input size limit"));}
    let blocks=input.len().div_ceil(65_535).max(1);
    let stored=2+5*blocks+input.len()+4;
    if stored>crate::MAX_CODED_VIDEO_BYTES{return Err(limit("zlib encoded size limit"));}
    let mut out=Vec::new();out.try_reserve_exact(stored).map_err(|_|limit("zlib output allocation"))?;
    out.extend_from_slice(&[0x78,0x01]);
    if !try_fixed(&mut out,input,stored-4) || out.len()>=stored-4{
        out.truncate(2);
        for i in 0..blocks{
            let begin=i*65_535;let end=input.len().min(begin+65_535);
            let len=(end-begin) as u16;
            out.push(u8::from(i+1==blocks));out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());out.extend_from_slice(&input[begin..end]);
        }
    }
    out.extend_from_slice(&adler(input).to_be_bytes());Ok(out)
}

/// Emit a fresh independent sync-flushed zlib stream for ZMBV keyframes.
/// Use bounded fixed-code compression or stored blocks, and empty stored flush.
pub fn encode_sync(input:&[u8])->Result<Vec<u8>>{
    if input.len()>MAX_PLAIN{return Err(limit("zlib sync input size limit"))}
    let blocks=input.len().div_ceil(65_535).max(1);let stored=2+5*blocks+input.len()+5;
    if stored>crate::MAX_CODED_VIDEO_BYTES{return Err(limit("zlib sync encoded size limit"))}
    let mut out=Vec::new();out.try_reserve_exact(stored).map_err(|_|limit("zlib sync allocation"))?;out.extend_from_slice(&[0x78,0x01]);
    if try_fixed_mode(&mut out,input,stored-4,true)&&out.len()<stored-4{out.extend_from_slice(&[0,0,255,255]);}
    else{out.truncate(2);for i in 0..blocks{let begin=i*65_535;let end=input.len().min(begin+65_535);let len=(end-begin)as u16;out.push(0);out.extend_from_slice(&len.to_le_bytes());out.extend_from_slice(&(!len).to_le_bytes());out.extend_from_slice(&input[begin..end]);}out.extend_from_slice(&[0,0,0,255,255]);}
    Ok(out)
}

#[cfg(test)]
mod tests{
    use super::*;
    fn hex(s:&str)->Vec<u8>{s.as_bytes().chunks_exact(2).map(|p|u8::from_str_radix(std::str::from_utf8(p).unwrap(),16).unwrap()).collect()}
    // RFC 1950 example checksum plus streams generated independently by Python
    // stdlib zlib (level 0, Z_FIXED, and default level 6 respectively).
    #[test]fn known_stored_fixed_dynamic_and_empty_members(){
        assert_eq!(adler(b"Wikipedia"),0x11e60398);
        assert!(inflate(&hex("789c030000000001"),0).unwrap().is_empty());
        assert_eq!(inflate(&hex("7801010b00f4ff68656c6c6f20776f726c641a0b045d"),11).unwrap(),b"hello world");
        for (n,btype,h) in [
            (100,1,"7801636064e11490543174084c61a01513008c210d8a"),
            (8000,2,"789cedc6310d00200c00b091f0ece3e5c7000eb0300ff8d78010daabd17a8eb9f6a91baaaaaaaaaaaaaaaaaaaaaaaaaaaaaabff601ce754599")
        ]{
            let v=hex(h);assert_eq!((v[2]>>1)&3,btype);
            let expect:Vec<u8>=(0..n).map(|i|((i%11)*(i%11)) as u8).collect();
            assert_eq!(inflate(&v,n).unwrap(),expect);
        }
    }
    #[test]fn strict_wrapper_lengths_checksum_and_block_ceiling(){
        let good=encode(b"hello world").unwrap();
        for n in 0..good.len(){assert!(inflate(&good[..n],11).is_err(),"accepted truncation {n}");}
        assert!(inflate(&good,10).is_err());assert!(inflate(&good,12).is_err());
        let mut b=good.clone();*b.last_mut().unwrap()^=1;assert!(inflate(&b,11).is_err());
        let mut b=good.clone();b.insert(b.len()-4,0);assert!(inflate(&b,11).is_err());
        let mut b=good.clone();b[1]^=1;assert!(inflate(&b,11).is_err());
        let mut b=good.clone();b[1]=0x20;assert_eq!(inflate(&b,11).unwrap_err().kind,ErrorKind::Unsupported);
        let mut b=hex("7801010100ffff7800790079");assert!(inflate(&b,1).is_err());
        b[2]=7;assert!(inflate(&b,1).is_err());
        assert_eq!(inflate(&good,MAX_PLAIN+1).unwrap_err().kind,ErrorKind::ResourceLimit);
        let mut b=vec![0x78,1];
        for _ in 0..MAX_BLOCKS{b.extend_from_slice(&[0,0,0,255,255]);}
        b.extend_from_slice(&[1,0,0,255,255,0,0,0,1]);
        assert_eq!(inflate(&b,0).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
    #[test]fn singleton_absent_distance_and_bad_huffman_trees(){
        assert!(Tree::new(&[1,1,1],Alphabet::Literals).is_err());
        assert!(Tree::new(&[2,2],Alphabet::Distances).is_err());
        assert!(Tree::new(&[1],Alphabet::CodeLengths).is_err());
        assert!(Tree::new(&[1],Alphabet::Literals).is_ok());
        assert!(Tree::new(&[0],Alphabet::Distances).is_ok());
        let mut member=vec![0x78,1];
        {let mut w=Put{out:&mut member,acc:0,bits:0,cap:1024};
         assert!(w.field(5,3) && w.field(0,5) && w.field(0,5) && w.field(14,4));
         for &s in &ORDER[..18]{assert!(w.field(match s{18=>1,0|1=>2,_=>0},3));}
         assert!(w.code(0,1) && w.field(127,7) && w.code(0,1) && w.field(107,7));
         assert!(w.code(3,2) && w.code(2,2) && w.code(0,1) && w.finish());}
        member.extend_from_slice(&[0,0,0,1]);assert!(inflate(&member,0).unwrap().is_empty());
    }
    #[test]fn respects_declared_history_window_and_rejects_reserved_codes(){
        let mut member=vec![0x08,0x1d]; // valid header, window 256, not 32768
        {let mut w=Put{out:&mut member,acc:0,bits:0,cap:4096};
         assert!(w.field(3,3));for _ in 0..257{assert!(w.literal(65));}
         assert!(w.pair(4,257) && w.literal(256) && w.finish());}
        member.extend_from_slice(&adler(&[65;261]).to_be_bytes());
        assert!(inflate(&member,261).is_err());
        member[..2].copy_from_slice(&[0x78,1]);assert_eq!(inflate(&member,261).unwrap(),[65;261]);
        for kind in 0..3{
            let mut member=vec![0x78,1];
            {let mut w=Put{out:&mut member,acc:0,bits:0,cap:4096};assert!(w.field(3,3));
             match kind{0=>assert!(w.literal(286)),1=>assert!(w.literal(257)&&w.code(30,5)),_=>assert!(w.pair(3,1))};
             assert!(w.literal(256)&&w.finish());}
            member.extend_from_slice(&[0,0,0,1]);assert!(inflate(&member,3).is_err());
        }
    }
    #[test]fn deterministic_fixed_and_multiblock_stored_round_trips(){
        let mut noise=vec![0u8;140000];let mut rng=7u32;
        for b in &mut noise{rng^=rng<<13;rng^=rng>>17;rng^=rng<<5;*b=rng as u8;}
        for data in [&[][..],&[7][..],&[5;20000][..],&noise[..65535],&noise[..65536],noise.as_slice()]{
            let e=encode(data).unwrap();assert_eq!(encode(data).unwrap(),e);
            assert!(e.len()<=6+5*data.len().div_ceil(65535).max(1)+data.len());
            assert_eq!(inflate(&e,data.len()).unwrap(),data);
        }
        let repeated=encode(&[5;20000]).unwrap();assert_eq!((repeated[2]>>1)&3,1);assert!(repeated.len()<256);
        let uncompressible=encode(&noise).unwrap();assert_eq!((uncompressible[2]>>1)&3,0);
    }
}

#[test]
fn bounded_member_preserves_strict_checks(){
 let raw=b"variable length member";let stream=encode(raw).unwrap();
 assert_eq!(inflate_bounded(&stream,raw.len()+100).unwrap(),raw);
 assert!(inflate(&stream,raw.len()+100).is_err());assert!(inflate_bounded(&stream,raw.len()-1).is_err());
 let mut bad=stream.clone();let last=bad.len()-1;bad[last]^=1;assert!(inflate_bounded(&bad,100).is_err());
 let mut tail=stream;tail.push(0);assert!(inflate_bounded(&tail,100).is_err());
}
