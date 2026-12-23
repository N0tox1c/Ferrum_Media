//! Classic TIFF: one top-left chunky unsigned Gray8/16 (BlackIsZero) or RGB24/48 or straight RGBA8/16 raster.
//! Strip offsets/counts are explicit. Each PackBits row is independent. No
//! general metadata passthrough. Accept absent density or the fixed nominal
//! 72 DPI profile (written by this encoder and FFmpeg's bitexact encoder).
//! Reject software/user tags, non-default color/sample interpretation, pages,
//! shared ranges and hidden gap data. One zero byte of alignment is allowed.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};
use std::ops::Range;

fn bad(s:&'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,s) }
fn unsupported(s:&'static str)->MediaError { MediaError::new(ErrorKind::Unsupported,s) }
fn limit(s:&'static str)->MediaError { MediaError::new(ErrorKind::ResourceLimit,s) }

#[derive(Clone,Copy,PartialEq,Eq)]
enum Endian { Le, Be }
impl Endian {
    // All callers establish the containing field's extent first.
    fn word(self,b:&[u8])->u16 {
        let w=[b[0],b[1]];
        match self {Self::Le=>u16::from_le_bytes(w),Self::Be=>u16::from_be_bytes(w)}
    }
    fn long(self,b:&[u8])->u32 {
        let w=[b[0],b[1],b[2],b[3]];
        match self {Self::Le=>u32::from_le_bytes(w),Self::Be=>u32::from_be_bytes(w)}
    }
}
fn range(start:u32,len:usize,total:usize)->Result<Range<usize>> {
    let a=usize::try_from(start).map_err(|_|bad("TIFF host offset"))?;
    let b=a.checked_add(len).filter(|&b|b<=total).ok_or_else(||bad("TIFF range outside input"))?;
    Ok(a..b)
}
fn profile(s:VideoShape)->Result<(usize,usize,Endian)> {
    match s.format {
        PixelId::Gray8=>Ok((1,1,Endian::Le)),PixelId::Rgb24=>Ok((3,1,Endian::Le)),
        PixelId::Gray16Le=>Ok((1,2,Endian::Le)),PixelId::Gray16Be=>Ok((1,2,Endian::Be)),
        PixelId::Rgb48Le=>Ok((3,2,Endian::Le)),PixelId::Rgb48Be=>Ok((3,2,Endian::Be)),
        PixelId::Rgba8=>Ok((4,1,Endian::Le)),PixelId::Rgba64Le=>Ok((4,2,Endian::Le)),PixelId::Rgba64Be=>Ok((4,2,Endian::Be)),
        _=>Err(unsupported("TIFF supports unsigned packed grayscale/RGB/RGBA 8/16 bit"))
    }
}
#[derive(Clone,Copy)]
struct Tag<'a> {id:u16,ty:u16,n:usize,bytes:&'a[u8],endian:Endian}
impl Tag<'_> {
    fn number(self,idx:usize)->Result<u32>{
        if idx>=self.n {return Err(bad("TIFF tag count mismatch"));}
        match self.ty {
            3=>Ok(u32::from(self.endian.word(&self.bytes[2*idx..]))),
            4=>Ok(self.endian.long(&self.bytes[4*idx..])),
            _=>Err(bad("TIFF integer type expected")),
        }
    }
    fn density(self)->bool {
        let num=self.endian.long(self.bytes);let den=self.endian.long(&self.bytes[4..]);
        den!=0 && u64::from(num)==72*u64::from(den)
    }
}
fn unpack_strip(input:&[u8],output:&mut[u8],row:usize)->Result<()> {
    let (mut src,mut dst)=(0,0);
    while src<input.len() {
        let h=input[src];src+=1;
        if h==128 {continue;}
        let n=if h<=127 {usize::from(h)+1}else{257-usize::from(h)};
        if dst==output.len() || n>row-dst%row || n>output.len()-dst {
            return Err(bad("TIFF PackBits run crosses row or strip extent"));
        }
        if h<=127 {
            let from=input.get(src..src+n).ok_or_else(||bad("truncated TIFF PackBits literal"))?;
            output[dst..dst+n].copy_from_slice(from);src+=n;
        }else{
            let v=*input.get(src).ok_or_else(||bad("truncated TIFF PackBits repeat"))?;
            output[dst..dst+n].fill(v);src+=1;
        }
        dst+=n;
    }
    if dst!=output.len() {return Err(bad("short TIFF PackBits strip"));}
    Ok(())
}

pub fn decode(input:&[u8],shape:VideoShape)->Result<Vec<u8>> {
    let (c,depth,desired)=profile(shape)?; let extent=shape.bytes()?;
    if input.len()>crate::MAX_CODED_VIDEO_BYTES {return Err(limit("TIFF coded size limit"));}
    let header=input.get(..8).ok_or_else(||bad("truncated TIFF header"))?;
    let e=match &header[..2] {b"II"=>Endian::Le,b"MM"=>Endian::Be,_=>return Err(bad("invalid TIFF byte order"))};
    if e.word(&header[2..])!=42 {return Err(unsupported("requires classic TIFF"));}
    let ifd=e.long(&header[4..]);
    let count=usize::from(e.word(&input[range(ifd,2,input.len())?]));
    if count==0 || count>24 {return Err(limit("invalid or excessive TIFF tag count"));}
    let ir=range(ifd,2+12*count+4,input.len())?;
    let ib=&input[ir.clone()];
    if e.long(&ib[ib.len()-4..])!=0 {return Err(unsupported("multipage TIFF"));}
    let height=shape.height as usize; let row=shape.width as usize*c*depth;
    let mut occupied=Vec::new();
    occupied.try_reserve_exact(2+count+height).map_err(|_|limit("TIFF span table allocation"))?;
    occupied.push(0..8);occupied.push(ir);
    let mut tags=Vec::new();tags.try_reserve_exact(count).map_err(|_|limit("TIFF tag allocation"))?;
    let mut last=0;
    for entry in ib[2..2+12*count].chunks_exact(12) {
        let id=e.word(entry); let ty=e.word(&entry[2..]); let count=e.long(&entry[4..]);
        if id<=last {return Err(bad("duplicate or unsorted TIFF tags"));} last=id;
        let n=usize::try_from(count).map_err(|_|bad("TIFF host count"))?;
        let valid=match id {
            254 => ty==4 && n==1,                            // NewSubfileType=0
            256|257|278 => matches!(ty,3|4) && n==1,
            258|339 => ty==3 && n==c,                       // Bits/SampleFormat
            259|262|266|274|277|284|296|317|338 => ty==3 && n==1,
            273|279 => matches!(ty,3|4) && (1..=height).contains(&n),
            282|283 => ty==5 && n==1,                       // unsigned RATIONAL
            _=>return Err(unsupported("unsupported TIFF tag or metadata")),
        };
        if !valid {return Err(bad("invalid TIFF tag type or count"));}
        let unit=match ty {3=>2,4=>4,5=>8,_=>return Err(bad("invalid TIFF type"))};
        let size=n.checked_mul(unit).ok_or_else(||limit("TIFF field size"))?;
        let value=if size<=4 {&entry[8..8+size]} else {
            let r=range(e.long(&entry[8..]),size,input.len())?;
            let value=&input[r.clone()];occupied.push(r);value
        };
        tags.push(Tag{id,ty,n,bytes:value,endian:e});
    }
    let get=|id:u16|tags.iter().copied().find(|t|t.id==id);
    let required=|id| get(id).ok_or_else(||bad("missing required TIFF field"));
    let scalar=|id,default|->Result<u32>{get(id).map(|t|t.number(0)).transpose().map(|x|x.unwrap_or(default))};
    if required(256)?.number(0)?!=shape.width || required(257)?.number(0)?!=shape.height {
        return Err(bad("TIFF dimensions differ from stream"));
    }
    if required(262)?.number(0)?!=(if c==1 {1}else{2}) || scalar(277,1)?!=c as u32 {
        return Err(unsupported("TIFF photometric or sample layout"));
    }
    if c==4 {
        if required(338)?.number(0)?!=2 {return Err(unsupported("TIFF alpha must be unassociated"));}
    } else if get(338).is_some(){return Err(unsupported("TIFF unexpected extra samples"));}
    let bits=required(258)?;
    for i in 0..c {
        if bits.number(i)?!=8*depth as u32 || get(339).map(|t|t.number(i)).transpose()?.unwrap_or(1)!=1 {
            return Err(unsupported("TIFF sample format or depth"));
        }
    }
    if scalar(254,0)?!=0 || scalar(266,1)?!=1 || scalar(274,1)?!=1 || scalar(284,1)?!=1 || scalar(317,1)?!=1 {
        return Err(unsupported("TIFF subfile, fill order, orientation, predictor or planar layout"));
    }
    match (get(282),get(283),get(296)) {
        (None,None,None)=>(),
        (Some(x),Some(y),_) if x.density() && y.density() && scalar(296,2)?==2=>(),
        _=>return Err(unsupported("non-default TIFF pixel-density metadata")),
    }
    let compression=scalar(259,1)?;
    if !matches!(compression,1|32773) {return Err(unsupported("unsupported TIFF compression"));}
    let rows=scalar(278,u32::MAX)?.min(shape.height) as usize;
    if rows==0 {return Err(bad("TIFF rows per strip is zero"));}
    let strips=height.div_ceil(rows);
    let offsets=required(273)?;let sizes=required(279)?;
    if offsets.n!=strips || sizes.n!=strips {return Err(bad("TIFF strip count mismatch"));}
    let mut segments=Vec::new();
    segments.try_reserve_exact(strips).map_err(|_|limit("TIFF strip allocation"))?;
    for i in 0..strips {
        let size=usize::try_from(sizes.number(i)?).map_err(|_|bad("TIFF host strip length"))?;
        if size==0 {return Err(bad("empty TIFF strip"));}
        let src=range(offsets.number(i)?,size,input.len())?;
        let dst=(i*rows*row)..((i*rows+rows).min(height)*row);
        if compression==1 && size!=dst.len() {return Err(bad("TIFF raw strip length mismatch"));}
        occupied.push(src.clone());segments.push((src,dst));
    }
    occupied.sort_unstable_by_key(|r|r.start);
    let mut end=0;
    for r in occupied {
        if r.start<end || (r.start!=end && !(r.start==end+1 && end%2==1 && input[end]==0)) {
            return Err(bad("TIFF overlapping ranges or unreferenced gap"));
        }
        end=r.end;
    }
    if end!=input.len() && !(end+1==input.len() && end%2==1 && input[end]==0) {return Err(bad("TIFF trailing data"));}
    let mut out=Vec::new();out.try_reserve_exact(extent).map_err(|_|limit("TIFF raster allocation"))?;out.resize(extent,0);
    for (s,d) in segments {
        if compression==1 {out[d].copy_from_slice(&input[s]);} else {unpack_strip(&input[s],&mut out[d],row)?;}
    }
    if depth==2 && desired!=e {for x in out.chunks_exact_mut(2){x.swap(0,1);}}
    Ok(out)
}

// Deterministic independent PackBits scanline parsing. Runs of three or more
// are repeats; shorter runs fit inside literals. Packets never span rows.
fn visit_pack(row:&[u8],mut emit:impl FnMut(&[u8])) {
    let triple=|i:usize| i+2<row.len() && row[i]==row[i+1] && row[i]==row[i+2];
    let mut i=0;
    while i<row.len() {
        if triple(i) {
            let mut n=3;
            while n<128 && i+n<row.len() && row[i+n]==row[i] {n+=1;}
            emit(&[(257-n) as u8,row[i]]);i+=n;
        } else {
            let start=i;i+=1;
            while i-start<128 && i<row.len() && !triple(i) {i+=1;}
            emit(&[(i-start-1) as u8]);emit(&row[start..i]);
        }
    }
}

pub fn encode(shape:VideoShape,pixels:&[u8])->Result<Vec<u8>> {
    let (c,depth,desired)=profile(shape)?;let n=shape.bytes()?;
    if pixels.len()!=n {return Err(bad("TIFF frame size mismatch"));}
    let row=shape.width as usize*c*depth;let mut packed=0;
    // Canonical output is little-endian TIFF. Match input sample order
    // using one checked allocation only for a big-endian source.
    let mut converted=Vec::new();
    let pixels=if depth==2 && desired==Endian::Be {
        converted.try_reserve_exact(n).map_err(|_|limit("TIFF byte-order conversion allocation"))?;
        for x in pixels.chunks_exact(2){converted.extend_from_slice(&[x[1],x[0]]);} &converted[..]
    }else{pixels};
    for r in pixels.chunks_exact(row) {visit_pack(r,|s|packed+=s.len());}
    let compress=packed<n;
    let coded=if compress{packed}else{n};
    const TAGS:usize=13;
    let tags=TAGS+usize::from(c==4);
    let aux=8+2+tags*12+4;
    let xres=aux+if c>1{2*c}else{0};
    let strip=xres+16;
    let file=strip+ coded; // extent <= MAX_VIDEO_BYTES and coded <= extent
    if file>crate::MAX_CODED_VIDEO_BYTES || file>u32::MAX as usize {return Err(limit("TIFF output limit"));}
    let mut out=Vec::new();out.try_reserve_exact(file).map_err(|_|limit("TIFF output allocation"))?;
    out.extend_from_slice(b"II\x2a\x00\x08\x00\x00\x00");
    out.extend_from_slice(&(tags as u16).to_le_bytes());
    let fields:[(u16,u16,u32,u32);TAGS]=[
        (254,4,1,0),(256,4,1,shape.width),(257,4,1,shape.height),
        (258,3,c as u32,if c>1{aux as u32}else{8*depth as u32}),(259,3,1,if compress{32773}else{1}),
        (262,3,1,if c>1{2}else{1}),(273,4,1,strip as u32),(277,3,1,c as u32),
        (278,4,1,shape.height),(279,4,1,coded as u32),(282,5,1,xres as u32),
        (283,5,1,(xres+8) as u32),(296,3,1,2),
    ];
    for (id,ty,count,val) in fields {
        out.extend_from_slice(&id.to_le_bytes());out.extend_from_slice(&ty.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());out.extend_from_slice(&val.to_le_bytes());
    }
    if c==4 {
        out.extend_from_slice(&338u16.to_le_bytes());out.extend_from_slice(&3u16.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());out.extend_from_slice(&2u32.to_le_bytes());
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    if c>1 {let bits=8*depth as u16;for _ in 0..c{out.extend_from_slice(&bits.to_le_bytes());}}
    for _ in 0..2 {out.extend_from_slice(&72u32.to_le_bytes());out.extend_from_slice(&1u32.to_le_bytes());}
    if compress {
        for r in pixels.chunks_exact(row) {visit_pack(r,|s|out.extend_from_slice(s));}
    }else{out.extend_from_slice(pixels);}
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shape(w:u32,h:u32,format:PixelId)->VideoShape { VideoShape {width:w,height:h,format} }
    fn big_endian_strips()->Vec<u8> {
        // Independent layout: ten tags, two LONG tables, physically reversed
        // strips. First logical strip uses both repeats and literals.
        let mut v=b"MM\x00\x2a\x00\x00\x00\x08".to_vec();
        let fields:[(u16,u16,u32,u32);10]=[
            (256,3,1,4),(257,4,1,3),(258,3,1,8),(259,3,1,32773),(262,3,1,1),
            (273,4,2,134),(277,3,1,1),(278,3,1,2),(279,4,2,142),(284,3,1,1)];
        v.extend_from_slice(&10u16.to_be_bytes());
        for (t,ty,n,val) in fields {
            v.extend_from_slice(&t.to_be_bytes());v.extend_from_slice(&ty.to_be_bytes());v.extend_from_slice(&n.to_be_bytes());
            if ty==3 {v.extend_from_slice(&(val as u16).to_be_bytes());v.extend_from_slice(&[0,0]);}
            else{v.extend_from_slice(&val.to_be_bytes());}
        }
        v.extend_from_slice(&0u32.to_be_bytes());
        for n in [154u32,150,8,3] {v.extend_from_slice(&n.to_be_bytes());}
        v.extend_from_slice(&[253,99,128,0]); // 3-byte strip + zero alignment
        v.extend_from_slice(&[128,253,5,3,1,2,3,4]);
        v
    }

    #[test]
    fn straight_alpha_required_and_preserved(){
      for format in [PixelId::Rgba8,PixelId::Rgba64Le,PixelId::Rgba64Be]{
        let s=shape(17,19,format);let raw:Vec<u8>=(0..s.bytes().unwrap()).map(|i|(i*37+10)as u8).collect();
        let b=encode(s,&raw).unwrap();assert_eq!(decode(&b,s).unwrap(),raw);
        let at=10+13*12;
        assert_eq!(&b[at..at+2],&338u16.to_le_bytes());
        for v in [0u32,1,3]{let mut bad=b.clone();bad[at+8..at+12].copy_from_slice(&v.to_le_bytes());assert!(decode(&bad,s).is_err());}
        let mut bad=b.clone();bad[at..at+2].copy_from_slice(&337u16.to_le_bytes());assert!(decode(&bad,s).is_err());
      }
    }
    #[test]
    fn exact_sixteen_bit_formats_and_endian(){
      for (le,be) in [(PixelId::Gray16Le,PixelId::Gray16Be),(PixelId::Rgb48Le,PixelId::Rgb48Be)]{
        let l=shape(17,19,le);let b=shape(17,19,be);
        for raw in [vec![0xff;l.bytes().unwrap()],(0..l.bytes().unwrap()).map(|i|(i*37+10) as u8).collect()]{
            let wire=encode(l,&raw).unwrap();let mut swapped=raw.clone();for x in swapped.chunks_exact_mut(2){x.swap(0,1);}
            assert_eq!(wire,encode(b,&swapped).unwrap());assert_eq!(decode(&wire,l).unwrap(),raw);
            assert_eq!(decode(&wire,b).unwrap(),swapped);assert!(decode(&wire[..wire.len()-1],l).is_err());
        }
      }
    }
    #[test]
    fn big_endian_two_strips_allow_noop_and_honor_logical_order() {
        let v=big_endian_strips();
        assert_eq!(decode(&v,shape(4,3,PixelId::Gray8)).unwrap(),[5,5,5,5,1,2,3,4,99,99,99,99]);
    }

    #[test]
    fn packbits_exact_128_lengths_and_row_limits() {
        let mut literal=vec![127];literal.extend(0..128);
        let mut out=[0;128];unpack_strip(&literal,&mut out,128).unwrap();
        assert_eq!(out[127],127);
        unpack_strip(&[128,129,42,128],&mut out,128).unwrap();assert_eq!(out,[42;128]);
        for bad in [&[129][..],&[127,1],&[128],&[249,1],&[253,1,253,2,0,9]] {
            let mut out=[0;8];assert!(unpack_strip(bad,&mut out,4).is_err());
        }
    }

    #[test]
    fn encoding_selects_strictly_smaller_payload_and_roundtrips_both_formats() {
        for fmt in [PixelId::Gray8,PixelId::Rgb24] {
            for w in [1,2,3,127,128,129,258] {
                let s=shape(w,3,fmt);let n=s.bytes().unwrap();
                for data in [vec![201;n],(0..n).map(|k|(3*k%251) as u8).collect()] {
                    let coded=encode(s,&data).unwrap();
                    let comp=u16::from_le_bytes(coded[66..68].try_into().unwrap());
                    let compressed=data.iter().all(|v|*v==201) && (n/3)>=3;
                    assert_eq!(comp,if compressed{32773}else{1});
                    assert_eq!(decode(&coded,s).unwrap(),data);
                }
            }
        }
        assert!(encode(shape(1,1,PixelId::Gray8),&[]).is_err());
        assert!(encode(shape(1,1,PixelId::Bgr24),&[0;3]).is_err());
    }

    #[test]
    fn aliases_wrap_extra_page_and_hidden_bytes_are_rejected() {
        let original=big_endian_strips(); let s=shape(4,3,PixelId::Gray8);
        for (at,value) in [(134,150u32),(134,130),(134,u32::MAX),(142,u32::MAX),(130,8)] {
            let mut v=original.clone();v[at..at+4].copy_from_slice(&value.to_be_bytes());
            assert!(decode(&v,s).is_err());
        }
        for cut in 0..original.len() {assert!(decode(&original[..cut],s).is_err());}
        let mut v=original.clone();v.push(94);assert!(decode(&v,s).is_err());
        let mut v=original.clone();v[153]=17;assert!(decode(&v,s).is_err());
        let mut v=original;v[18]=0;v[19]=3;assert!(decode(&v,s).is_err());
    }

    #[test]
    fn refuses_unsupported_tag_types_values_and_metadata_instead_of_discarding() {
        let s=shape(7,4,PixelId::Rgb24);
        let base=encode(s,&[33;84]).unwrap();
        // Mutations to IFD fields only; index of entry 0 is 10.
        for (field,delta,value) in [(0,0,270u16),(3,2,4),(3,4,1),(4,8,5),
            (5,8,3),(7,8,4),(8,8,0),(10,2,4),(12,8,3)] {
            let mut v=base.clone();let i=10+12*field+delta;v[i..i+2].copy_from_slice(&value.to_le_bytes());
            assert!(decode(&v,s).is_err(),"entry {field}, {delta}");
        }
        let mut v=base;let at=u32::from_le_bytes(v[138..142].try_into().unwrap()) as usize;
        v[at..at+4].copy_from_slice(&90u32.to_le_bytes());
        assert_eq!(decode(&v,s).unwrap_err().kind,ErrorKind::Unsupported);
    }
}
