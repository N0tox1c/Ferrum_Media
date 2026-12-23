//! GIF87a / GIF89a still-image profile: one full opaque image and exact RGB
//! palette, no quantization. Non-square pixels, looping, timing, annotations,
//! compositing, transparency and embedded/plain text are not silently lost.
//! At widths >8, accept one inert zero octet emitted by FFmpeg only when
//! EOI was byte-aligned; require the subblock terminator and exact trailer.
//! Accept a neutral graphic-control extension (unspecified/do-not-dispose,
//! zero delay, no transparent color or user input). Sorting hints are advisory.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};
use std::collections::HashMap;

fn bad(s:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidData,s)}
fn unsupported(s:&'static str)->MediaError {MediaError::new(ErrorKind::Unsupported,s)}
fn limit(s:&'static str)->MediaError {MediaError::new(ErrorKind::ResourceLimit,s)}
fn layout(shape:VideoShape)->Result<(usize,usize)> {
    let n=shape.bytes()?;
    let bpp=match shape.format {PixelId::Rgb24=>3,PixelId::Rgba8=>4,_=>return Err(unsupported("GIF still profile requires RGB24 or RGBA8"))};
    Ok((n,bpp))
}
struct Cursor<'a>{bytes:&'a [u8]}
impl<'a> Cursor<'a>{
    fn take(&mut self,n:usize)->Result<&'a[u8]>{
        let (s,r)=self.bytes.split_at_checked(n).ok_or_else(||bad("truncated GIF member"))?;
        self.bytes=r;Ok(s)
    }
    fn byte(&mut self)->Result<u8>{Ok(self.take(1)?[0])}
    fn word(&mut self)->Result<u16>{let b=self.take(2)?; Ok(u16::from_le_bytes([b[0],b[1]]))}
    fn table(&mut self,flag:u8)->Result<&'a[u8]>{
        self.take(3*(2usize<<(flag&7)))
    }
}
// Consume data sub-blocks in place. Codes may straddle byte and block edges.
struct SubBits<'a,'b>{
    cursor:&'b mut Cursor<'a>, block:&'a[u8], acc:u32, bits:u8,
}
impl SubBits<'_,'_>{
    fn code(&mut self,width:u8)->Result<u16>{
        while self.bits<width{
            if self.block.is_empty(){
                let n=usize::from(self.cursor.byte()?);
                if n==0{return Err(bad("GIF LZW subblocks ended before end code"));}
                self.block=self.cursor.take(n)?;
            }
            self.acc|=u32::from(self.block[0])<<self.bits;self.block=&self.block[1..];self.bits+=8;
        }
        let v=self.acc&((1u32<<width)-1);self.acc>>=width;self.bits-=width;Ok(v as u16)
    }
    fn finish(self,width:u8)->Result<()> {
        let n=self.cursor.byte()?;
        if self.block.is_empty() && n==0{return Ok(());}
        // FFmpeg's GIF encoder flushes one zero octet if EOI ended exactly
        // on a byte boundary. At widths >8 it cannot encode any extra code.
        // Accept *only* this inert padding, in the current or next subblock.
        if self.bits==0 && width>8 {
            if self.block==[0] && n==0{return Ok(());}
            if self.block.is_empty() && n==1 && self.cursor.take(2)?==[0,0]{return Ok(());}
        }
        Err(bad("bytes after GIF LZW end code"))
    }
}
struct Raster<'a>{
    out:Vec<u8>,table:&'a[u8],w:usize,h:usize,bpp:usize,
    x:usize,y:usize,count:usize,pass:usize,interlaced:bool,
}
impl<'a> Raster<'a>{
    fn new(shape:VideoShape,n:usize,bpp:usize,table:&'a[u8],interlaced:bool)->Result<Self>{
        let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|limit("GIF raster allocation"))?;
        out.resize(n,0);
        Ok(Self{out,table,w:shape.width as usize,h:shape.height as usize,bpp,x:0,y:0,count:0,pass:0,interlaced})
    }
    fn put(&mut self,index:u8)->Result<()>{
        if self.count==self.w*self.h || self.y>=self.h{return Err(bad("GIF expansion exceeds raster"));}
        let i=usize::from(index)*3;
        let rgb=self.table.get(i..i+3).ok_or_else(||bad("GIF index outside active color table"))?;
        let p=(self.y*self.w+self.x)*self.bpp;
        self.out[p..p+3].copy_from_slice(rgb);if self.bpp==4{self.out[p+3]=255;}
        self.count+=1;self.x+=1;
        if self.x==self.w {
            self.x=0;
            if self.interlaced {
                const START:[usize;4]=[0,4,2,1];const STEP:[usize;4]=[8,8,4,2];
                self.y+=STEP[self.pass];
                while self.y>=self.h && self.pass<3{self.pass+=1;self.y=START[self.pass];}
            }else{self.y+=1;}
        }
        Ok(())
    }
}
fn expand(code:u16,next:u16,clear:u16,prefix:&[u16;4096],suffix:&[u8;4096],
          stack:&mut [u8;4096],r:&mut Raster<'_>)->Result<u8>{
    let mut at=code;let mut n=0;
    while at>=clear{
        if at<clear+2 || at>=next || n>=stack.len(){return Err(bad("invalid GIF LZW dictionary reference"));}
        stack[n]=suffix[at as usize];n+=1;at=prefix[at as usize];
    }
    let first=at as u8;r.put(first)?;
    for &v in stack[..n].iter().rev(){r.put(v)?;}
    Ok(first)
}
fn decode_lzw(r:&mut Raster<'_>,c:&mut Cursor<'_>)->Result<()>{
    let min=c.byte()?;if !(2..=8).contains(&min){return Err(bad("GIF LZW minimum code size outside 2..8"));}
    let clear=1u16<<min;let end=clear+1;let mut next=end+1;let mut width=min+1;
    let mut prefix=[0u16;4096];let mut suffix=[0u8;4096];let mut stack=[0u8;4096];
    let mut reader=SubBits{cursor:c,block:&[],acc:0,bits:0};let mut prev=None;
    // GIF recommends an initial clear, but the specified initial dictionary is
    // equally unambiguous if a producer begins directly with a literal.
    loop{
        let code=reader.code(width)?;
        if code==clear{next=end+1;width=min+1;prev=None;continue;}
        if code==end{
            if r.count!=r.w*r.h{return Err(bad("GIF LZW end code before full raster"));}
            return reader.finish(width);
        }
        let first=if code<next{
            expand(code,next,clear,&prefix,&suffix,&mut stack,r)?
        }else if code==next{
            let p=prev.ok_or_else(||bad("GIF forward reference without previous code"))?;
            let first=expand(p,next,clear,&prefix,&suffix,&mut stack,r)?;r.put(first)?;first
        }else{return Err(bad("GIF LZW code beyond next dictionary entry"));};
        if let Some(p)=prev{
            if next<4096{
                prefix[next as usize]=p;suffix[next as usize]=first;next+=1;
                if next==(1u16<<width) && width<12 {width+=1;}
            }
        }
        prev=Some(code);
    }
}
pub fn decode(input:&[u8],shape:VideoShape)->Result<Vec<u8>>{
    if input.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(limit("GIF coded input limit"));}
    let (n,bpp)=layout(shape)?;let mut c=Cursor{bytes:input};
    let version=c.take(6)?;
    if version!=b"GIF87a" && version!=b"GIF89a"{return Err(bad("invalid GIF header"));}
    let w=c.word()?;let h=c.word()?;
    if u32::from(w)!=shape.width || u32::from(h)!=shape.height{return Err(bad("GIF screen differs from selected shape"));}
    let screen=c.byte()?;let bg=usize::from(c.byte()?);let aspect=c.byte()?;
    if aspect!=0 && aspect!=49{return Err(unsupported("GIF non-square pixel aspect cannot be represented"));}
    let global=if screen&0x80!=0{
        let t=c.table(screen)?;if bg>=t.len()/3{return Err(bad("GIF background index outside table"));}Some(t)
    }else{None};
    let mut gce=false;
    loop{
        match c.byte()? {
            0x2c=>break,
            0x21=>{
                let label=c.byte()?;
                if label!=0xf9{return Err(unsupported("GIF application, text and comment extensions not supported"));}
                if gce || version!=b"GIF89a" || c.byte()?!=4{return Err(bad("invalid or duplicate GIF graphic control"));}
                let control=c.byte()?;let delay=c.word()?;let _transparent_index=c.byte()?;
                if c.byte()?!=0 || control&0xe0!=0{return Err(bad("invalid GIF graphic control fields"));}
                if delay!=0 || !matches!(control,0|4){return Err(unsupported("GIF timing, transparency, user input or disposal not supported"));}
                gce=true;
            }
            _=>return Err(bad("GIF has no valid full-image descriptor")),
        }
    }
    let x=c.word()?;let y=c.word()?;let iw=c.word()?;let ih=c.word()?;
    if x!=0 || y!=0 || iw!=w || ih!=h{return Err(unsupported("partial GIF image canvas unsupported"));}
    let desc=c.byte()?;if desc&0x18!=0{return Err(bad("reserved GIF image descriptor bits"));}
    let table=if desc&0x80!=0{c.table(desc)?}else{global.ok_or_else(||bad("GIF image has no color table"))?};
    let mut raster=Raster::new(shape,n,bpp,table,desc&0x40!=0)?;
    decode_lzw(&mut raster,&mut c)?;
    match c.byte()?{
        0x3b if c.bytes.is_empty()=>Ok(raster.out),
        0x2c|0x21=>Err(unsupported("GIF additional frame or extension not supported")),
        _=>Err(bad("invalid GIF trailer or trailing bytes")),
    }
}

fn color(p:&[u8])->u32{u32::from_be_bytes([0,p[0],p[1],p[2]])}
struct Codes<'a>{
    out:&'a mut Vec<u8>,acc:u32,bits:u8,block:usize,used:u8,
    min:u8,width:u8,wire_next:u16,previous:bool,
}
impl Codes<'_>{
    fn byte(&mut self,v:u8){
        if self.used==0 || self.used==255{
            self.block=self.out.len();self.out.push(0);self.used=0;
        }
        self.used+=1;self.out.push(v);self.out[self.block]=self.used;
    }
    fn code(&mut self,v:u16){
        self.acc|=u32::from(v)<<self.bits;self.bits+=self.width;
        while self.bits>=8 {self.byte(self.acc as u8);self.acc>>=8;self.bits-=8;}
    }
    fn clear(&mut self){
        self.code(1<<self.min);
        self.width=self.min+1;self.wire_next=(1<<self.min)+2;self.previous=false;
    }
    fn data(&mut self,v:u16){
        self.code(v);
        // Track the receiver's dictionary separately: it installs a new prefix
        // only after seeing the next emitted data code, one step after encoder.
        if self.previous && self.wire_next<4096 {
            self.wire_next+=1;
            if self.wire_next==(1u16<<self.width) && self.width<12 {self.width+=1;}
        }
        self.previous=true;
    }
    fn finish(mut self){
        self.code((1<<self.min)+1);
        if self.bits!=0{self.byte(self.acc as u8);}
        self.out.push(0);
    }
}
pub fn encode(shape:VideoShape,pixels:&[u8])->Result<Vec<u8>>{
    let (n,bpp)=layout(shape)?;if pixels.len()!=n{return Err(bad("GIF input extent differs from selected shape"));}
    let mut palette=Vec::<u32>::new();palette.try_reserve_exact(256).map_err(|_|limit("GIF palette allocation"))?;
    for p in pixels.chunks_exact(bpp){
        if bpp==4 && p[3]!=255{return Err(unsupported("GIF profile requires fully opaque alpha"));}
        let col=color(p);
        if let Err(i)=palette.binary_search(&col){
            if palette.len()==256{return Err(unsupported("GIF would need lossy palette quantization"));}
            palette.insert(i,col);
        }
    }
    let size=palette.len().max(2).next_power_of_two();
    let depth=size.trailing_zeros() as u8;let min=depth.max(2);let clear=1u16<<min;
    // One data code per pixel in the worst case, plus clear/end and at most
    // one additional clear per >=3838 insertions, all at <=12 bits.
    let np=n/bpp;let codes=np+np/3838+3;let coded=(codes*12).div_ceil(8);
    let extent=27+3*size+coded+coded.div_ceil(255);
    if extent>crate::MAX_CODED_VIDEO_BYTES{return Err(limit("GIF draft coded size limit"));}
    let mut out=Vec::new();out.try_reserve_exact(extent).map_err(|_|limit("GIF output allocation"))?;
    out.extend_from_slice(b"GIF87a");let w=(shape.width as u16).to_le_bytes();let h=(shape.height as u16).to_le_bytes();
    out.extend_from_slice(&w);out.extend_from_slice(&h);out.extend_from_slice(&[0xf0|(depth-1),0,0]);
    for &v in &palette{out.extend_from_slice(&v.to_be_bytes()[1..]);}
    out.resize(13+3*size,0);
    out.extend_from_slice(&[0x2c,0,0,0,0]);out.extend_from_slice(&w);out.extend_from_slice(&h);out.push(0);out.push(min);
    let mut dictionary=HashMap::<(u16,u8),u16>::new();
    dictionary.try_reserve(4096).map_err(|_|limit("GIF dictionary allocation"))?;
    let mut writer=Codes{out:&mut out,acc:0,bits:0,block:0,used:0,min,width:min+1,wire_next:clear+2,previous:false};
    writer.clear();let mut next=clear+2;let mut prefix=None;
    for p in pixels.chunks_exact(bpp){
        let index=palette.binary_search(&color(p)).map_err(|_|bad("GIF palette membership changed"))? as u8;
        if let Some(old)=prefix{
            if let Some(&v)=dictionary.get(&(old,index)){prefix=Some(v);continue;}
            writer.data(old);
            if next<4096 {dictionary.insert((old,index),next);next+=1;}
            else {writer.clear();dictionary.clear();next=clear+2;}
        }
        prefix=Some(u16::from(index));
    }
    writer.data(prefix.ok_or_else(||bad("empty GIF raster"))?);writer.finish();out.push(0x3b);
    Ok(out)
}

#[cfg(test)]
mod tests{
    use super::*;
    fn shape(w:u32,h:u32,format:PixelId)->VideoShape {VideoShape{width:w,height:h,format}}
    const COLORS:[u8;12]=[252,1,2, 1,251,3, 5,7,250, 4,2,1];
    // Independent hand-packed 3-bit examples. Split codes across subblocks.
    fn example(w:u16,h:u16,interlace:bool,local:bool,body:&[u8])->Vec<u8>{
        let mut b=b"GIF89a".to_vec();b.extend_from_slice(&w.to_le_bytes());b.extend_from_slice(&h.to_le_bytes());
        b.extend_from_slice(&[if local{0}else{0x81},0,0]);if !local{b.extend_from_slice(&COLORS);}
        b.extend_from_slice(&[0x2c,0,0,0,0]);b.extend_from_slice(&w.to_le_bytes());b.extend_from_slice(&h.to_le_bytes());
        b.push((if local{0x81}else{0})|(if interlace{0x40}else{0}));
        if local{b.extend_from_slice(&COLORS);}
        b.push(2);for &v in body{b.extend_from_slice(&[1,v]);}b.extend_from_slice(&[0,0x3b]);b
    }

    #[test]fn kwkwk_and_interlace_local_table_match_independent_rasters(){
        // CLEAR, literal 0, not-yet-defined code 6 (= "00"), EOI.
        let kw=example(3,1,false,false,&[0x84,0x0b]);
        assert_eq!(decode(&kw,shape(3,1,PixelId::Rgb24)).unwrap(),COLORS[..3].repeat(3));
        // Stored row order 0,4,2,1,3 with a clear before every literal.
        for local in [true,false]{
            let inter=example(1,5,true,local,&[4,67,49,92,1]);
            let rows=decode(&inter,shape(1,5,PixelId::Rgba8)).unwrap();
            let expected:Vec<u8>=[0usize,1,2,3,1].into_iter().flat_map(|i|[COLORS[i*3],COLORS[i*3+1],COLORS[i*3+2],255]).collect();
            assert_eq!(rows,expected);
        }
    }

    #[test]fn exact_extent_eoi_and_subblock_completeness_are_required(){
        let s=shape(1,1,PixelId::Rgb24);
        let b=example(1,1,false,false,&[0x44,1]);assert_eq!(decode(&b,s).unwrap(),COLORS[..3]);
        for n in 0..b.len(){assert!(decode(&b[..n],s).is_err(),"accepted truncated prefix {n}");}
        for data in [&[0x2c][..], &[0x84,0x0b], &[0x7c,1], &[0x74,1], &[0x44,1,0]]{
            assert!(decode(&example(1,1,false,false,data),s).is_err());
        }
        let mut x=b.clone();x.push(0);assert!(decode(&x,s).is_err());
        let mut x=b;x[12]=64;assert_eq!(decode(&x,s).unwrap_err().kind,ErrorKind::Unsupported);
    }

    #[test]fn aligned_high_width_eoi_accepts_only_one_inert_zero_octet(){
        // Nine-bit codes: CLEAR, 0,1,2,3,1,0, END. Exactly 72 bits.
        let packed=[0,1,4,16,48,32,0,128,128];
        let mut b=example(6,1,false,false,&packed);b[35]=8;
        let s=shape(6,1,PixelId::Rgb24);
        let reference=decode(&b,s).unwrap();
        for tail in [&[1,0][..],&[1,1],&[2,0,0]] {
            let at=b.len()-2;let mut padded=b.clone();padded.splice(at..at,tail.iter().copied());
            if tail==[1,0] {assert_eq!(decode(&padded,s).unwrap(),reference);}
            else {assert!(decode(&padded,s).is_err());}
        }
        let at=b.len()-4;let mut same=b.clone();
        same[at]=2;same.insert(at+2,0);assert_eq!(decode(&same,s).unwrap(),reference);
        // The same all-zero extra byte is not allowed after a non-aligned EOI,
        // even at a nine-bit width (CLEAR, 0, END: 27 bits).
        let mut partial=example(1,1,false,false,&[0,1,4,4]);partial[35]=8;
        let s=shape(1,1,PixelId::Rgb24);assert!(decode(&partial,s).is_ok());
        let at=partial.len()-2;partial.splice(at..at,[1,0]);assert!(decode(&partial,s).is_err());
    }
    #[test]fn reject_timing_transparency_metadata_and_multiple_frames(){
        let s=shape(1,1,PixelId::Rgb24);let b=example(1,1,false,false,&[0x44,1]);
        let neutral=[0x21,0xf9,4,4,0,0,0,0];
        let attach=|ext:&[u8]| {let mut x=b.clone();x.splice(25..25,ext.iter().copied());x};
        assert_eq!(decode(&attach(&neutral),s).unwrap(),COLORS[..3]);
        for (i,v) in [(3,1),(3,2),(3,8),(3,12),(4,1)]{let mut ctl=neutral;ctl[i]=v;
            assert_eq!(decode(&attach(&ctl),s).unwrap_err().kind,ErrorKind::Unsupported);}
        assert!(decode(&attach(&neutral.repeat(2)),s).is_err());
        for label in [0xffu8,0xfe,1]{assert_eq!(decode(&attach(&[0x21,label,0]),s).unwrap_err().kind,ErrorKind::Unsupported);}
        let mut multi=b.clone();multi.pop();multi.extend_from_slice(&b[25..]);assert_eq!(decode(&multi,s).unwrap_err().kind,ErrorKind::Unsupported);
        let mut partial=b;partial[26]=1;assert_eq!(decode(&partial,s).unwrap_err().kind,ErrorKind::Unsupported);
    }

    #[test]fn no_palette_or_alpha_loss_and_deterministic_at_all_code_widths(){
        let mut state=0x40cafeu32;let mut src=Vec::new();
        for _ in 0..65536{state^=state<<13;state^=state>>17;state^=state<<5;let v=state as u8;src.extend_from_slice(&[v,v.rotate_left(2),255-v]);}
        let s=shape(256,256,PixelId::Rgb24);let member=encode(s,&src).unwrap();assert_eq!(encode(s,&src).unwrap(),member);
        assert_eq!(decode(&member,s).unwrap(),src);
        let rgba=shape(1,1,PixelId::Rgba8);
        assert_eq!(encode(rgba,&[1,2,3,254]).unwrap_err().kind,ErrorKind::Unsupported);
        let mut many=Vec::new();for i in 0u16..257 {let [r,g]=i.to_le_bytes();many.extend_from_slice(&[r,g,0]);}
        assert_eq!(encode(shape(257,1,PixelId::Rgb24),&many).unwrap_err().kind,ErrorKind::Unsupported);
        for n in [1,2,3,4,7,8,15,16,31,32,63,64,127,128,255,256] {
            let mut rgb=Vec::new();for i in 0..n{rgb.extend_from_slice(&[i as u8,4,3,255]);}
            let s=shape(n,1,PixelId::Rgba8);assert_eq!(decode(&encode(s,&rgb).unwrap(),s).unwrap(),rgb);
        }
    }
    #[test]fn size_limits_checked_before_allocation(){
        assert_eq!(decode(b"GIF89a",shape(4097,1,PixelId::Rgb24)).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert_eq!(encode(shape(1,1,PixelId::Gray8),&[1]).unwrap_err().kind,ErrorKind::Unsupported);
        assert!(encode(shape(1,1,PixelId::Rgb24),&[1,2]).is_err());
    }
}
