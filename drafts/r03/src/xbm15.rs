//! X11 byte-oriented XBM bitmap, one binary gray image, no X10 short words.
//! C arrays are data, not code. We accept only a bounded literal grammar.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};
fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported literal XBM")}
fn alloc()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"XBM allocation")}
fn extent(s:VideoShape)->Result<(usize,usize)>{
    if s.format!=PixelId::Gray8{return Err(MediaError::new(ErrorKind::Unsupported,"XBM requires binary Gray8"))}
    let n=s.bytes()?;
    // text expansion is bounded to 512 KiB raster bits.
    if n>4*1024*1024{return Err(alloc())}
    Ok((n,(s.width as usize).div_ceil(8)))
}
pub fn supported(s:VideoShape)->bool{extent(s).is_ok()}
pub fn encode(s:VideoShape,raw:&[u8])->Result<Vec<u8>>{
    use std::fmt::Write;
    let (n,stride)=extent(s)?;
    if raw.len()!=n||raw.iter().any(|&v|v!=0&&v!=255){return Err(bad())}
    let mut out=String::new();
    out.try_reserve_exact(128+8*stride*s.height as usize).map_err(|_|alloc())?;
    write!(out,"#define image_width {}\n#define image_height {}\nstatic unsigned char image_bits[] = {{\n",s.width,s.height).map_err(|_|alloc())?;
    for (i,p) in raw.chunks_exact(s.width as usize).flat_map(|r|r.chunks(8)).enumerate(){
        let mut b=0;
        for (x,&v) in p.iter().enumerate(){if v==0 {b|=1<<x;}}
        if i>0 {out.push(',');}
        if i%12==0{out.push('\n');}
        write!(out," 0x{b:02x}").map_err(|_|alloc())?;
    }
    out.push_str("\n};\n"); Ok(out.into_bytes())
}
struct Tokens<'a>{s:&'a [u8],i:usize}
impl<'a> Tokens<'a>{
    fn new(s:&'a[u8])->Self{Self{s,i:0}}
    fn next(&mut self)->Option<&'a[u8]>{
        let mut i=self.i;
        while self.s.get(i).is_some_and(u8::is_ascii_whitespace){i+=1;}
        let start=i;
        let c=*self.s.get(i)?;
        i+=1;
        if c.is_ascii_alphanumeric()||c==b'_'{
            while self.s.get(i).is_some_and(|c|c.is_ascii_alphanumeric()||*c==b'_'){i+=1;}
        }
        self.i=i; Some(&self.s[start..i])
    }
    fn take(&mut self,s:&[u8])->Result<()>{if self.next()==Some(s){Ok(())}else{Err(bad())}}
}
fn decimal(s:&[u8])->Result<u32>{
    if s.is_empty()||!s.iter().all(u8::is_ascii_digit){return Err(bad())}
    std::str::from_utf8(s).map_err(|_|bad())?.parse().map_err(|_|bad())
}
fn prefix<'a>(tok:&'a[u8],suffix:&[u8])->Result<&'a[u8]>{
    let p=tok.strip_suffix(suffix).ok_or_else(bad)?;
    if p.is_empty()||p.len()>128||!(p[0].is_ascii_alphabetic()||p[0]==b'_')||!p.iter().all(|c|c.is_ascii_alphanumeric()||*c==b'_'){return Err(bad())}
    Ok(p)
}
fn hex(s:&[u8])->Result<u8>{
    if s.len()!=4||!(s.starts_with(b"0x")||s.starts_with(b"0X")){return Err(bad())}
    fn digit(c:u8)->Option<u8>{match c {b'0'..=b'9'=>Some(c-b'0'),b'a'..=b'f'=>Some(c-b'a'+10),b'A'..=b'F'=>Some(c-b'A'+10),_=>None}}
    Ok(digit(s[2]).ok_or_else(bad)?*16+digit(s[3]).ok_or_else(bad)?)
}
pub fn decode(bytes:&[u8],s:VideoShape)->Result<Vec<u8>>{
    let (n,stride)=extent(s)?;
    let count=stride*s.height as usize;
    if bytes.len()>4096+count*16{return Err(alloc())}
    let mut t=Tokens::new(bytes);
    t.take(b"#")?;t.take(b"define")?;
    let p=prefix(t.next().ok_or_else(bad)?,b"_width")?;
    if decimal(t.next().ok_or_else(bad)?)?!=s.width{return Err(bad())}
    t.take(b"#")?;t.take(b"define")?;
    if prefix(t.next().ok_or_else(bad)?,b"_height")?!=p||decimal(t.next().ok_or_else(bad)?)?!=s.height{return Err(bad())}
    t.take(b"static")?;
    if t.next()!=Some(b"unsigned"){return Err(bad())}
    t.take(b"char")?;
    if prefix(t.next().ok_or_else(bad)?,b"_bits")?!=p{return Err(bad())}
    for v in [b"[".as_slice(),b"]",b"=",b"{"]{t.take(v)?;}
    let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|alloc())?;
    for i in 0..count{
        let b=hex(t.next().ok_or_else(bad)?)?;
        let remain=s.width as usize-(i%stride)*8;
        for x in 0..remain.min(8){out.push(if b&(1<<x)!=0{0}else{255});}
        if i+1<count{t.take(b",")?;}
    }
    let next=t.next();
    if next==Some(b","){t.take(b"}")?;}else if next!=Some(b"}"){return Err(bad())}
    t.take(b";")?;
    if t.next().is_some(){return Err(bad())}
    Ok(out)
}
/// Validate the canonical literal grammar and exact raster byte count without
/// allocating or reconstructing decoded pixels (for the streaming parser).
pub(crate) fn inspect_literal85(bytes:&[u8])->Result<(u32,u32)>{
    let mut t=Tokens::new(bytes);
    t.take(b"#")?;t.take(b"define")?;
    let p=prefix(t.next().ok_or_else(bad)?,b"_width")?;
    let w=decimal(t.next().ok_or_else(bad)?)?;
    t.take(b"#")?;t.take(b"define")?;
    if prefix(t.next().ok_or_else(bad)?,b"_height")?!=p{return Err(bad())}
    let h=decimal(t.next().ok_or_else(bad)?)?;
    let (_,stride)=extent(VideoShape{width:w,height:h,format:PixelId::Gray8})?;
    let count=stride*h as usize;
    if bytes.len()>4096+count*16{return Err(alloc())}
    t.take(b"static")?;t.take(b"unsigned")?;t.take(b"char")?;
    if prefix(t.next().ok_or_else(bad)?,b"_bits")?!=p{return Err(bad())}
    for v in [b"[".as_slice(),b"]",b"=",b"{"]{t.take(v)?;}
    for i in 0..count{hex(t.next().ok_or_else(bad)?)?;if i+1<count{t.take(b",")?;}}
    let next=t.next();if next==Some(b","){t.take(b"}")?;}else if next!=Some(b"}"){return Err(bad())}
    t.take(b";")?;if t.next().is_some(){return Err(bad())}
    Ok((w,h))
}
#[cfg(test)]
mod tests{
    use super::*;
    fn s(w:u32,h:u32)->VideoShape{VideoShape{width:w,height:h,format:PixelId::Gray8}}
    #[test] fn rows_and_lsb(){
        let mut raw=[255;18];raw[0]=0;raw[8]=0;raw[10]=0;
        let expected=b"#define image_width 9\n#define image_height 2\nstatic unsigned char image_bits[] = {\n 0x01, 0x01, 0x02, 0x00\n};\n";
        assert_eq!(decode(expected,s(9,2)).unwrap(),raw);
        assert_eq!(decode(&encode(s(9,2),&raw).unwrap(),s(9,2)).unwrap(),raw);
    }
    #[test] fn reject_nonliteral_and_bounds(){
        let header="#define a_width 1\n#define a_height 1\nstatic unsigned char a_bits[] = {";
        for end in ["0x100};","0x01,0x02};","0xff|0x01};","};","0x01}; int evil;","0x01"]{assert!(decode(format!("{header}{end}").as_bytes(),s(1,1)).is_err())}
        assert!(encode(s(1,1),&[1]).is_err());assert!(encode(s(1,1),&[]).is_err());assert!(!supported(s(4096,4096)));
    }
}
