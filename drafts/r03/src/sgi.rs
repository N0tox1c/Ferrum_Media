//! SGI RGB image (big-endian 512-byte header). Only normal, 8-bit, full-range
//! grayscale or RGB; no alpha, colormap, name or nonzero reserved fields.
//! SGI planes/scanlines start at the bottom left; API rasters are packed
//! top-down pixels. RLE rows are sliced by both offset and length; exact row
//! aliases are allowed but partial overlaps, holes and trailers are not.
//! Accept canonical end-of-row and FFmpeg's length-delimited equivalent only
//! after the full width; our RLE writer always emits a terminator.
use crate::video::VideoShape;
use fm_core::layout::PixelId;
use fm_core::{ErrorKind, MediaError, Result};

const HEADER:usize=512;
fn bad(s:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidData,s)}
fn unsupported(s:&'static str)->MediaError {MediaError::new(ErrorKind::Unsupported,s)}
fn limit(s:&'static str)->MediaError {MediaError::new(ErrorKind::ResourceLimit,s)}
fn be16(b:&[u8],i:usize)->u16 {u16::from_be_bytes([b[i],b[i+1]])}
fn be32(b:&[u8],i:usize)->u32 {u32::from_be_bytes([b[i],b[i+1],b[i+2],b[i+3]])}
fn zeroed(n:usize)->Result<Vec<u8>> {
    let mut v=Vec::new();v.try_reserve_exact(n).map_err(|_|limit("SGI allocation"))?;
    v.resize(n,0);Ok(v)
}

struct Layout {w:usize,h:usize,c:usize,n:usize,rows:usize,table_end:usize}
impl Layout {
    fn new(shape:VideoShape)->Result<Self> {
        let c=match shape.format {PixelId::Gray8=>1,PixelId::Rgb24=>3,_=>return Err(unsupported("SGI Gray8/RGB24 only"))};
        let n=shape.bytes()?; // dimensions <=4096, tight payload <=16 MiB
        let w=shape.width as usize;let h=shape.height as usize;
        let rows=h*c;
        Ok(Self{w,h,c,n,rows,table_end:HEADER+8*rows})
    }
    fn logical(&self,row:usize)->(usize,usize) {
        (self.h-1-row%self.h,row/self.h)
    }
    fn read_plane(&self,packed:&[u8],row:usize,scratch:&mut[u8]){
        let (y,c)=self.logical(row);
        let start=y*self.w*self.c;
        for (x,p) in scratch.iter_mut().zip(packed[start..start+self.w*self.c].chunks_exact(self.c)) {
            *x=p[c];
        }
    }
    fn write_plane(&self,packed:&mut[u8],row:usize,values:&[u8]){
        let (y,c)=self.logical(row);
        let start=y*self.w*self.c;
        for (x,p) in values.iter().zip(packed[start..start+self.w*self.c].chunks_exact_mut(self.c)) {
            p[c]=*x;
        }
    }
}
fn expand(encoded:&[u8],out:&mut[u8])->Result<()> {
    let (mut i,mut x)=(0,0);
    while i<encoded.len() {
        let header=encoded[i];i+=1;
        let n=usize::from(header&127);
        if n==0 {
            if x!=out.len() || i!=encoded.len() {return Err(bad("SGI misplaced end-of-row"));}
            return Ok(());
        }
        let dst=out.get_mut(x..x+n).ok_or_else(||bad("SGI run exceeds row"))?;
        if header&128!=0 {
            let src=encoded.get(i..i+n).ok_or_else(||bad("SGI truncated literal"))?;
            dst.copy_from_slice(src);i+=n;
        }else{
            dst.fill(*encoded.get(i).ok_or_else(||bad("SGI truncated repeat"))?);i+=1;
        }
        x+=n;
    }
    if x!=out.len(){return Err(bad("SGI short RLE row"));}
    Ok(())
}

pub fn decode(input:&[u8],shape:VideoShape)->Result<Vec<u8>> {
    let l=Layout::new(shape)?;
    if input.len()>crate::MAX_CODED_VIDEO_BYTES{return Err(limit("SGI coded size limit"));}
    let h=input.get(..HEADER).ok_or_else(||bad("short SGI header"))?;
    if be16(h,0)!=474 {return Err(bad("SGI magic"));}
    if h[3]!=1 || h[2]>1 {return Err(unsupported("SGI storage mode or depth"));}
    if usize::from(be16(h,6))!=l.w || usize::from(be16(h,8))!=l.h || usize::from(be16(h,10))!=l.c {
        return Err(bad("SGI dimensions or channels differ from stream"));
    }
    let valid_dim=match be16(h,4){1=>l.h==1&&l.c==1,2=>l.c==1,3=>true,_=>false};
    if !valid_dim{return Err(bad("SGI inconsistent dimension field"));}
    if be32(h,12)!=0 || be32(h,16)!=255 || be32(h,104)!=0 || h[24..104].iter().any(|&v|v!=0){
        return Err(unsupported("SGI range, colormap or name metadata"));
    }
    if h[20..24].iter().chain(&h[108..]).any(|&v|v!=0){return Err(bad("SGI nonzero reserved field"));}

    if h[2]==0 {
        if input.len()!=HEADER+l.n{return Err(bad("SGI raw raster length mismatch"));}
        let mut out=zeroed(l.n)?;
        for (k,plane_row) in input[HEADER..].chunks_exact(l.w).enumerate(){l.write_plane(&mut out,k,plane_row);}
        return Ok(out);
    }
    if input.len()<l.table_end{return Err(bad("truncated SGI RLE tables"));}
    let offsets=&input[HEADER..HEADER+4*l.rows];let lengths=&input[HEADER+4*l.rows..l.table_end];
    let span=|k:usize|->Result<(usize,usize)>{
        let at=usize::try_from(be32(offsets,4*k)).map_err(|_|bad("SGI offset too large"))?;
        let n=usize::try_from(be32(lengths,4*k)).map_err(|_|bad("SGI length too large"))?;
        // A nonempty packet emits >=1 byte using <=2 input bytes per output.
        if at<l.table_end || n==0 || n>2*l.w+1 {return Err(bad("SGI invalid scanline offset or size"));}
        let end=at.checked_add(n).filter(|&v|v<=input.len()).ok_or_else(||bad("SGI scanline beyond file"))?;
        Ok((at,end))
    };
    let mut ranges=Vec::new();ranges.try_reserve_exact(l.rows).map_err(|_|limit("SGI range table"))?;
    for k in 0..l.rows {ranges.push(span(k)?);}
    ranges.sort_unstable();ranges.dedup();
    let mut end=l.table_end;
    for (a,b) in ranges {if a!=end {return Err(bad("SGI scanline overlap or gap"));}end=b;}
    if end!=input.len(){return Err(bad("SGI trailing data"));}
    let mut out=zeroed(l.n)?;let mut scratch=zeroed(l.w)?;
    for k in 0..l.rows {
        let (a,b)=span(k)?;
        expand(&input[a..b],&mut scratch)?;l.write_plane(&mut out,k,&scratch);
    }
    Ok(out)
}

fn pack(row:&[u8],mut emit:impl FnMut(&[u8])) {
    let triple=|i:usize|i+2<row.len()&&row[i]==row[i+1]&&row[i]==row[i+2];
    let mut i=0;
    while i<row.len() {
        if triple(i) {
            let mut n=3;while n<127&&i+n<row.len()&&row[i+n]==row[i]{n+=1;}
            emit(&[n as u8,row[i]]);i+=n;
        }else{
            let begin=i;i+=1;
            while i-begin<127&&i<row.len()&&!triple(i){i+=1;}
            emit(&[128|(i-begin) as u8]);emit(&row[begin..i]);
        }
    }
    emit(&[0]);
}

pub fn encode(shape:VideoShape,pixels:&[u8])->Result<Vec<u8>> {
    let l=Layout::new(shape)?;
    if pixels.len()!=l.n {return Err(bad("SGI packed pixels length mismatch"));}
    let raw=HEADER+l.n;
    let mut scratch=zeroed(l.w)?;
    let mut rle=l.table_end;
    for row in 0..l.rows {
        if rle>=raw {break;}
        l.read_plane(pixels,row,&mut scratch);
        pack(&scratch,|s|rle+=s.len());
    }
    let compressed=rle<raw;
    let size=if compressed{rle}else{raw};
    if size>crate::MAX_CODED_VIDEO_BYTES || size>u32::MAX as usize{return Err(limit("SGI coded size limit"));}
    let mut out=zeroed(size)?;
    out[0..2].copy_from_slice(&474u16.to_be_bytes());
    out[2]=u8::from(compressed);out[3]=1;
    // Grayscale is always emitted as a 2-D raster, including height one.
    // Baseline dimension-one rows are readable here, but not by all consumers.
    let dim:u16=if l.c==3{3}else{2};
    out[4..6].copy_from_slice(&dim.to_be_bytes());out[6..8].copy_from_slice(&(l.w as u16).to_be_bytes());
    out[8..10].copy_from_slice(&(l.h as u16).to_be_bytes());out[10..12].copy_from_slice(&(l.c as u16).to_be_bytes());
    out[16..20].copy_from_slice(&255u32.to_be_bytes());
    if !compressed {
        for (k,dst) in out[HEADER..].chunks_exact_mut(l.w).enumerate(){l.read_plane(pixels,k,dst);}
    }else{
        let mut pos=l.table_end;
        for k in 0..l.rows {
            l.read_plane(pixels,k,&mut scratch);
            let start=pos;
            pack(&scratch,|s|{out[pos..pos+s.len()].copy_from_slice(s);pos+=s.len();});
            let a=HEADER+4*k;let n=a+4*l.rows;
            out[a..a+4].copy_from_slice(&(start as u32).to_be_bytes());
            out[n..n+4].copy_from_slice(&((pos-start) as u32).to_be_bytes());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shape(w:u32,h:u32,format:PixelId)->VideoShape { VideoShape{width:w,height:h,format} }
    fn header(storage:u8,w:u16,h:u16,c:u16)->Vec<u8> {
        let mut v=vec![0;512];
        v[0..4].copy_from_slice(&[1,218,storage,1]);
        v[4..6].copy_from_slice(&(if c==3{3u16}else{2}).to_be_bytes());
        v[6..8].copy_from_slice(&w.to_be_bytes());v[8..10].copy_from_slice(&h.to_be_bytes());
        v[10..12].copy_from_slice(&c.to_be_bytes());v[19]=255;v
    }
    #[test]
    fn known_raw_rgb_order_and_vertical_direction_are_exact() {
        let mut f=header(0,2,2,3);
        f.extend_from_slice(&[7,10,1,4,8,11,2,5,9,12,3,6]);
        let s=shape(2,2,PixelId::Rgb24);
        let packed:Vec<u8>=(1..=12).collect();
        assert_eq!(decode(&f,s).unwrap(),packed);
        assert_eq!(encode(s,&packed).unwrap(),f);
    }
    #[test]
    fn single_gray_row_reads_legacy_dimension_one_and_emits_2d() {
        let s=shape(3,1,PixelId::Gray8);
        let mut f=header(0,3,1,1);f[5]=1;f.extend_from_slice(&[11,22,33]);
        assert_eq!(decode(&f,s).unwrap(),[11,22,33]);
        assert_eq!(be16(&encode(s,&[11,22,33]).unwrap(),4),2);
    }
    #[test]
    fn indexed_rows_may_be_shared_or_physically_out_of_order() {
        let s=shape(3,3,PixelId::Gray8);
        let mut f=header(1,3,3,1);
        for x in [541u32,536,541,2,5,2] {f.extend_from_slice(&x.to_be_bytes());}
        f.extend_from_slice(&[131,7,8,9,0,3,55]); // canonical literal and FFmpeg-style repeat
        assert_eq!(decode(&f,s).unwrap(),[55,55,55,7,8,9,55,55,55]);
        for (off,val) in [(512,542u32),(516,535),(520,u32::MAX),(524,3),(528,4),(532,0)] {
            let mut bad=f.clone();bad[off..off+4].copy_from_slice(&val.to_be_bytes());
            assert!(decode(&bad,s).is_err(),"field {off}");
        }
        let mut extra=f;extra.push(9);assert!(decode(&extra,s).is_err());
    }
    #[test]
    fn rle_terminal_literals_and_maximum_run_lengths() {
        let mut pixels=[0;127];
        for eor in [vec![],vec![0],vec![128]] {
            let mut v=vec![127,88];v.extend_from_slice(&eor);expand(&v,&mut pixels).unwrap();
            assert_eq!(pixels,[88;127]);
            let mut v=vec![255];v.extend(0..127);v.extend_from_slice(&eor);
            expand(&v,&mut pixels).unwrap();assert_eq!(pixels[126],126);
        }
        for wrong in [&[0][..],&[127],&[127,3,0,0],&[126,3,0],&[255,9],&[127,3,1,4]] {
            assert!(expand(wrong,&mut pixels).is_err());
        }
    }
    #[test]
    fn no_header_metadata_bad_extents_or_unknown_planes_are_accepted(){
        let s=shape(1,1,PixelId::Gray8);
        let mut v=header(0,1,1,1);v.push(72);
        for len in 0..v.len(){assert!(decode(&v[..len],s).is_err());}
        for (off,x) in [(0,0),(2,3),(3,2),(5,4),(7,0),(9,2),(11,4),(15,5),(19,254),
                         (23,1),(24,1),(106,1),(511,7)] {
            let mut k=v.clone();k[off]=x;assert!(decode(&k,s).is_err(),"field {off}");
        }
        v.push(0);assert!(decode(&v,s).is_err());
        assert!(encode(shape(4097,1,PixelId::Gray8),&[]).is_err());
        assert!(encode(shape(1,1,PixelId::Bgr24),&[1,2,3]).is_err());
        assert!(encode(shape(1,1,PixelId::Gray8),&[]).is_err());
    }
    #[test]
    fn encoder_counts_table_cost_and_rows_before_selecting_compression(){
        for fmt in [PixelId::Gray8,PixelId::Rgb24] {
            for w in [1,2,10,127,128,255,383] {
                let s=shape(w,3,fmt);let n=s.bytes().unwrap();
                for data in [vec![57;n],(0..n).map(|i|(i%251) as u8).collect()] {
                    let f=encode(s,&data).unwrap();
                    assert!(f.len()<=512+n);
                    if w>=127&&data.iter().all(|&b|b==57) {
                        assert_eq!(f[2],1);assert!(f.len()<512+n);
                        assert_eq!(f.last(),Some(&0));
                    }else{assert_eq!(f[2],0);}
                    assert_eq!(decode(&f,s).unwrap(),data);
                }
            }
        }
    }
}
