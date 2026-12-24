//! Strict XPM3 C-string image decoder, 8-bit straight RGBA. Only hexadecimal
//! #RRGGBB and None colors. One static char array, no escapes, preprocessor,
//! named colors, hotspot/extensions, or other C syntax. Never executes code.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind,MediaError,Result};

fn bad()->MediaError{MediaError::new(ErrorKind::InvalidData,"invalid or unsupported bounded XPM3 image")}
fn limit()->MediaError{MediaError::new(ErrorKind::ResourceLimit,"XPM allocation or extent")}
pub fn supported(s:VideoShape)->bool{s.format==PixelId::Rgba8&&s.bytes().is_ok()}
fn number(v:&[u8])->Result<usize>{
    if v.is_empty()||v.len()>5||!v.iter().all(u8::is_ascii_digit){return Err(bad());}
    std::str::from_utf8(v).map_err(|_|bad())?.parse().map_err(|_|bad())
}
struct Reader<'a>{b:&'a[u8],i:usize}
impl<'a> Reader<'a>{
    fn ws(&mut self){while self.b.get(self.i).is_some_and(u8::is_ascii_whitespace){self.i+=1;}}
    fn token(&mut self,t:&[u8])->Result<()>{
        self.ws();if !self.b[self.i..].starts_with(t){return Err(bad());}
        self.i+=t.len();Ok(())
    }
    fn word(&mut self)->Result<&'a[u8]>{
        self.ws();let a=self.i;
        while self.b.get(self.i).is_some_and(|x|x.is_ascii_alphanumeric()||*x==b'_'){self.i+=1;}
        if self.i==a||self.i-a>128{return Err(bad());}
        Ok(&self.b[a..self.i])
    }
    fn quoted(&mut self)->Result<&'a[u8]>{
        self.token(b"\"")?;let a=self.i;
        loop {
            let b=*self.b.get(self.i).ok_or_else(bad)?;
            if b==b'"'{let out=&self.b[a..self.i];self.i+=1;return Ok(out);}
            if !(32..=126).contains(&b)||b==b'\\'{return Err(bad());}
            self.i+=1;
        }
    }
    fn optional_comma(&mut self){self.ws();if self.b.get(self.i)==Some(&b','){self.i+=1;}}
}
fn key(v:&[u8])->[u8;4]{let mut k=[0;4];k[..v.len()].copy_from_slice(v);k}
fn color(v:&[u8])->Result<[u8;4]>{
    if v==b"None"{return Ok([0,0,0,0]);}
    if v.len()!=7||v[0]!=b'#'{return Err(bad());}
    let hex=|c|match c{b'0'..=b'9'=>Ok(c-b'0'),b'a'..=b'f'=>Ok(c-b'a'+10),b'A'..=b'F'=>Ok(c-b'A'+10),_=>Err(bad())};
    let mut out=[0,0,0,255];
    for i in 0..3{out[i]=(hex(v[1+2*i])?<<4)|hex(v[2+2*i])?;}
    Ok(out)
}
pub fn decode(input:&[u8],s:VideoShape)->Result<Vec<u8>>{
    if !supported(s){return Err(bad());}
    let n=s.bytes()?;
    if input.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(limit());}
    let mut r=Reader{b:input,i:0};r.token(b"/* XPM */")?;
    if r.word()?!=b"static"{return Err(bad());}
    let mut word=r.word()?;if word==b"const"{word=r.word()?;}
    if word!=b"char"{return Err(bad());}
    r.token(b"*")?;
    let name=r.word()?;if !name[0].is_ascii_alphabetic()&&name[0]!=b'_'{return Err(bad());}
    r.token(b"[")?;r.token(b"]")?;r.token(b"=")?;r.token(b"{")?;
    let hdr=r.quoted()?;r.token(b",")?;
    let mut words=hdr.split(u8::is_ascii_whitespace).filter(|v|!v.is_empty());
    let mut next=||number(words.next().ok_or_else(bad)?);
    let (w,h,colors,cpp)=(next()?,next()?,next()?,next()?);
    if words.next().is_some()||w!=s.width as usize||h!=s.height as usize||
       !(1..=1024).contains(&colors)||!(1..=3).contains(&cpp){return Err(bad());}
    let mut pal=std::collections::HashMap::<[u8;4],[u8;4]>::new();
    pal.try_reserve(colors).map_err(|_|limit())?;
    for _ in 0..colors{
        let row=r.quoted()?;r.token(b",")?;
        if row.len()<=cpp||!row[cpp].is_ascii_whitespace(){return Err(bad());}
        let mut words=row[cpp..].split(u8::is_ascii_whitespace).filter(|v|!v.is_empty());
        if words.next()!=Some(b"c"){return Err(bad());}
        let col=color(words.next().ok_or_else(bad)?)?;
        if words.next().is_some()||pal.insert(key(&row[..cpp]),col).is_some(){return Err(bad());}
    }
    let mut out=Vec::new();out.try_reserve_exact(n).map_err(|_|limit())?;
    for y in 0..h{
        let row=r.quoted()?;
        if row.len()!=w*cpp{return Err(bad());}
        for v in row.chunks_exact(cpp){out.extend_from_slice(pal.get(&key(v)).ok_or_else(bad)?);}
        if y+1==h{r.optional_comma();}else{r.token(b",")?;}
    }
    r.token(b"}")?;r.token(b";")?;r.ws();
    if r.i!=input.len(){return Err(bad());}
    Ok(out)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn exact_hex_transparency_and_space_key(){
        let s=VideoShape{width:3,height:1,format:PixelId::Rgba8};
        let raw=b"/* XPM */\nstatic const char *img[] = {\n\"3 1 3 1\",\n\"a c #123456\",\n\"  c #ABCDEF\",\n\". c None\",\n\"a .\"\n};\n";
        assert_eq!(decode(raw,s).unwrap(),[0x12,0x34,0x56,255,0xab,0xcd,0xef,255,0,0,0,0]);
        for i in 0..raw.len()-1{assert!(decode(&raw[..i],s).is_err());}
        let mut x=raw.to_vec();x.extend_from_slice(b"x");assert!(decode(&x,s).is_err());
    }
    #[test]fn duplicate_or_undefined_palette_rejected(){
        let s=VideoShape{width:1,height:1,format:PixelId::Rgba8};
        for r in [b"/* XPM */ static char*x[]={\"1 1 2 2\",\"ab c None\",\"ab c #000000\",\"ab\"};".as_slice(),
                   b"/* XPM */ static char*x[]={\"1 1 1 2\",\"ab c None\",\"ac\"};",
                   b"/* XPM */ static char*x[]={\"1 1 1 1\",\"a c #abc\",\"a\"};",
                   b"/* XPM */ static char*x[]={\"1 1 1 1\",\"a c red\",\"a\"};"]{assert!(decode(r,s).is_err());}
    }
}
