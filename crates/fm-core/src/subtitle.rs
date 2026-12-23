//! Bounded decoded subtitle values. No parser, renderer, URI resolution or markup execution.
use crate::{Epoch, ErrorKind, MediaError, MemoryBudget, Result, SharedBytes, StreamId, Timestamp};
use crate::frame::FrameAnnotations;

pub const MAX_TEXT_BYTES:usize=256<<10;
pub const MAX_BITMAP_BYTES:usize=8<<20;
pub const MAX_CANVAS_EDGE:usize=16384;
fn invalid(msg:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidData,msg)}
fn limit()->MediaError {MediaError::new(ErrorKind::ResourceLimit,"subtitle limit exceeded")}
fn overflow()->MediaError {MediaError::new(ErrorKind::Overflow,"subtitle rectangle overflow")}

/// These labels describe the syntax only. Even known markup stays uninterpreted.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum TextFormat {Plain, Ass, WebVtt, Opaque([u8;4])}
#[derive(Clone,Debug)]
pub struct CueText {format:TextFormat, text:SharedBytes}
impl CueText {
    pub fn from_utf8(format:TextFormat,budget:&MemoryBudget,raw:&[u8])->Result<Self> {
        if raw.len()>MAX_TEXT_BYTES {return Err(limit());}
        std::str::from_utf8(raw).map_err(|_|invalid("subtitle is not UTF-8"))?;
        Ok(Self{format,text:SharedBytes::copy_from_slice(budget,raw)?})
    }
    pub fn format(&self)->TextFormat {self.format}
    pub fn as_str(&self)->&str {std::str::from_utf8(self.text.as_slice()).expect("validated text remains immutable")}
    pub fn bytes(&self)->&[u8] {self.text.as_slice()}
}

/// Top-down, straight-alpha RGBA8; position is in canvas pixels. Visible row access never
/// exposes alignment padding. Negative strides, palettes and bottom-up layouts need explicit conversion.
#[derive(Clone,Debug)]
pub struct CueBitmap {x:usize,y:usize,width:usize,height:usize,stride:usize,pixels:SharedBytes}
impl CueBitmap {
    pub fn rgba8(x:usize,y:usize,width:usize,height:usize,stride:usize,pixels:SharedBytes)->Result<Self> {
        if width==0 || height==0 {return Err(invalid("empty subtitle rectangle"));}
        let right=x.checked_add(width).ok_or_else(overflow)?;
        let bottom=y.checked_add(height).ok_or_else(overflow)?;
        if right>MAX_CANVAS_EDGE || bottom>MAX_CANVAS_EDGE || pixels.len()>MAX_BITMAP_BYTES || stride>MAX_BITMAP_BYTES {return Err(limit());}
        let row=width.checked_mul(4).ok_or_else(overflow)?;
        if stride<row {return Err(invalid("subtitle stride shorter than row"));}
        let last=stride.checked_mul(height-1).ok_or_else(overflow)?;
        let needed=last.checked_add(row).ok_or_else(overflow)?;
        if needed>MAX_BITMAP_BYTES {return Err(limit());}
        // Only final-row padding may follow the last visible sample. Avoid stride*height overflow.
        if pixels.len()<needed || pixels.len()-needed>stride-row {return Err(invalid("invalid subtitle bitmap span"));}
        Ok(Self{x,y,width,height,stride,pixels})
    }
    pub fn rect(&self)->(usize,usize,usize,usize) {(self.x,self.y,self.width,self.height)}
    pub fn stride(&self)->usize {self.stride}
    pub fn row(&self,i:usize)->Result<&[u8]> {
        if i>=self.height {return Err(invalid("subtitle row out of range"));}
        let start=i.checked_mul(self.stride).ok_or_else(overflow)?;
        let end=start.checked_add(self.width.checked_mul(4).ok_or_else(overflow)?).ok_or_else(overflow)?;
        self.pixels.as_slice().get(start..end).ok_or_else(||invalid("subtitle row exceeds buffer"))
    }
}
pub const MAX_REGIONS:usize=64;
pub const MAX_REGIONS_VISIBLE_BYTES:usize=8<<20;
pub const MAX_REGIONS_VIEW_BYTES:usize=16<<20;

/// Ordered RGBA8 regions on an explicit canvas; overlap is preserved.
#[derive(Clone,Debug)]
pub struct CueRegions {canvas:(usize,usize), regions:Vec<CueBitmap>, visible_bytes:usize, view_bytes:usize}
impl CueRegions {
    pub fn new(width:usize,height:usize,regions:&[CueBitmap])->Result<Self> {
        if width==0 || height==0 || regions.is_empty() {return Err(invalid("empty subtitle canvas/list; use Clear to clear"));}
        if width>MAX_CANVAS_EDGE || height>MAX_CANVAS_EDGE || regions.len()>MAX_REGIONS {return Err(limit());}
        let mut visible=0usize; let mut views=0usize;
        for r in regions {
            let right=r.x.checked_add(r.width).ok_or_else(overflow)?;
            let bottom=r.y.checked_add(r.height).ok_or_else(overflow)?;
            if right>width || bottom>height {return Err(invalid("subtitle region outside declared canvas"));}
            let n=r.width.checked_mul(r.height).and_then(|v|v.checked_mul(4)).ok_or_else(overflow)?;
            visible=visible.checked_add(n).ok_or_else(overflow)?;
            views=views.checked_add(r.pixels.len()).ok_or_else(overflow)?;
            if visible>MAX_REGIONS_VISIBLE_BYTES || views>MAX_REGIONS_VIEW_BYTES {return Err(limit());}
        }
        let mut owned=Vec::new();owned.try_reserve_exact(regions.len()).map_err(|_|limit())?;
        owned.extend_from_slice(regions);
        Ok(Self{canvas:(width,height),regions:owned,visible_bytes:visible,view_bytes:views})
    }
    pub fn canvas(&self)->(usize,usize){self.canvas}
    pub fn regions(&self)->&[CueBitmap]{&self.regions}
    /// Sum over all rectangles, not their union; excludes stride padding.
    pub fn visible_bytes(&self)->usize {self.visible_bytes}
    /// Logical view lengths including padding, not unique allocation size.
    pub fn view_bytes(&self)->usize {self.view_bytes}
}
#[derive(Clone,Debug)]
pub enum CueBody {Text(CueText), Bitmap(CueBitmap), Regions(CueRegions), Clear}
#[derive(Clone,Debug)]
pub struct SubtitleCue {stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,body:CueBody,annotations:FrameAnnotations}
impl SubtitleCue {
    /// A signed PTS and independently validated optional duration. Unknown PTS/duration
    /// is never replaced with zero; Clear is not inferred from an empty text cue.
    pub fn new(stream:StreamId,epoch:Epoch,pts:Option<Timestamp>,body:CueBody,annotations:FrameAnnotations)->Self {
        Self{stream,epoch,pts,body,annotations}
    }
    pub fn stream(&self)->StreamId {self.stream}
    pub fn epoch(&self)->Epoch {self.epoch}
    pub fn pts(&self)->Option<Timestamp> {self.pts}
    pub fn annotations(&self)->&FrameAnnotations {&self.annotations}
    pub(crate) fn annotations_mut(&mut self) -> &mut FrameAnnotations { &mut self.annotations }
    pub fn duration(&self)->Option<Timestamp> {self.annotations.duration()}
    pub fn body(&self)->&CueBody {&self.body}
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TimeBase,packet::{PacketAnnotations,SideData,SideDataKind}};
    fn bytes(v:&[u8])->SharedBytes {SharedBytes::copy_from_slice(&MemoryBudget::new(v.len()),v).unwrap()}
    #[test] fn exact_text_and_annotation_roundtrip_without_execution() {
        let raw="<b>雪</b>\r\n\0{literal}";
        let budget=MemoryBudget::new(raw.len());
        let text=CueText::from_utf8(TextFormat::Opaque(*b"demo"),&budget,raw.as_bytes()).unwrap();
        let other=text.clone();assert_eq!(text.bytes().as_ptr(),other.bytes().as_ptr());
        let mut a=PacketAnnotations::default();a.push_side(SideData{kind:SideDataKind::Opaque{namespace:*b"sub ",type_id:3},data:bytes(&[0,255])}).unwrap();
        let pts=Timestamp::new(-1,TimeBase::new(1,90_000).unwrap());let duration=Timestamp::new(0,TimeBase::new(1,1000).unwrap());
        let cue=SubtitleCue::new(StreamId(3),Epoch(4),Some(pts),CueBody::Text(text),FrameAnnotations::new(Some(duration),a).unwrap());
        assert_eq!((cue.stream(),cue.epoch(),cue.pts(),cue.duration()),(StreamId(3),Epoch(4),Some(pts),Some(duration)));
        assert_eq!(cue.annotations().side_data()[0].data.as_slice(),&[0,255]);
        match cue.body(){CueBody::Text(t)=>{assert_eq!(t.as_str(),raw);assert_eq!(t.format(),TextFormat::Opaque(*b"demo"));},_=>panic!("wrong cue kind")}
        let clear=SubtitleCue::new(StreamId(3),Epoch(4),None,CueBody::Clear,FrameAnnotations::default());
        assert!(matches!(clear.body(),CueBody::Clear));assert_eq!((clear.pts(),clear.duration()),(None,None));
        drop(cue);assert_eq!(budget.used(),raw.len());drop(other);assert_eq!(budget.used(),0);
    }
    #[test] fn utf8_and_limits_reject_without_replacement() {
        let budget=MemoryBudget::new(0);
        assert_eq!(CueText::from_utf8(TextFormat::Plain,&budget,&[255]).unwrap_err().kind,ErrorKind::InvalidData);
        assert_eq!(CueText::from_utf8(TextFormat::Ass,&budget,&vec![0;MAX_TEXT_BYTES+1]).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert_eq!(CueText::from_utf8(TextFormat::Plain,&budget,b"x").unwrap_err().kind,ErrorKind::ResourceLimit);
        assert_eq!(CueText::from_utf8(TextFormat::Plain,&budget,b"").unwrap().as_str(),"");
    }
    #[test] fn ordered_regions_preserve_overlap_padding_and_immutable_pixels() {
        let a=CueBitmap::rgba8(1,1,1,1,4,bytes(&[1,2,3,4])).unwrap();
        let b=CueBitmap::rgba8(1,1,1,1,6,bytes(&[5,6,7,8,9,10])).unwrap();
        let rs=[b,a];let r=CueRegions::new(2,2,&rs).unwrap();
        assert_eq!((r.canvas(),r.visible_bytes(),r.view_bytes()),((2,2),8,10));
        assert_eq!(r.regions()[0].row(0).unwrap().as_ptr(),rs[0].row(0).unwrap().as_ptr());
        assert_eq!(r.regions()[0].row(0).unwrap(),&[5,6,7,8]);assert_eq!(r.regions()[1].row(0).unwrap(),&[1,2,3,4]);
        let cue=SubtitleCue::new(StreamId(3),Epoch(4),None,CueBody::Regions(r),FrameAnnotations::default());
        assert!(matches!(cue.body(),CueBody::Regions(x) if x.regions().len()==2));
    }
    #[test] fn canvas_and_last_region_fail_atomically() {
        let a=CueBitmap::rgba8(0,0,1,1,4,bytes(&[0;4])).unwrap();
        let b=CueBitmap::rgba8(2,0,1,1,4,bytes(&[1;4])).unwrap();let rs=[a.clone(),b];
        assert_eq!(CueRegions::new(2,1,&rs).unwrap_err().kind,ErrorKind::InvalidData);
        assert_eq!(rs[1].row(0).unwrap(),&[1;4]);assert!(CueRegions::new(3,1,&rs).is_ok());
        assert!(CueRegions::new(0,1,&rs[..1]).is_err());assert!(CueRegions::new(3,1,&[]).is_err());
        assert_eq!(CueRegions::new(MAX_CANVAS_EDGE+1,1,&rs[..1]).unwrap_err().kind,ErrorKind::ResourceLimit);
        assert!(CueRegions::new(1,1,&vec![a.clone();MAX_REGIONS]).is_ok());
        assert_eq!(CueRegions::new(1,1,&vec![a;MAX_REGIONS+1]).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
    #[test] fn visible_and_padded_region_limits_are_distinct() {
        let pixels=bytes(&vec![0;1<<20]);
        let full=CueBitmap::rgba8(0,0,512,512,2048,pixels.clone()).unwrap();
        let n=MAX_REGIONS_VISIBLE_BYTES/(1<<20);
        assert_eq!(CueRegions::new(512,512,&vec![full.clone();n]).unwrap().visible_bytes(),MAX_REGIONS_VISIBLE_BYTES);
        assert_eq!(CueRegions::new(512,512,&vec![full;n+1]).unwrap_err().kind,ErrorKind::ResourceLimit);
        let padded=CueBitmap::rgba8(0,0,1,1,1<<20,pixels).unwrap();let n=MAX_REGIONS_VIEW_BYTES/(1<<20);
        let r=CueRegions::new(1,1,&vec![padded.clone();n]).unwrap();assert_eq!((r.visible_bytes(),r.view_bytes()),(4*n,MAX_REGIONS_VIEW_BYTES));
        assert_eq!(CueRegions::new(1,1,&vec![padded;n+1]).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
    #[test] fn checked_bitmap_skips_padding() {
        let source=bytes(&[1,2,3,4,99,99,5,6,7,8]);
        let b=CueBitmap::rgba8(10,20,1,2,6,source.clone()).unwrap();assert_eq!(b.rect(),(10,20,1,2));
        assert_eq!(b.stride(),6);assert_eq!(b.row(0).unwrap(),&[1,2,3,4]);assert_eq!(b.row(1).unwrap(),&[5,6,7,8]);assert!(b.row(2).is_err());
        assert!(CueBitmap::rgba8(0,0,1,2,3,source.clone()).is_err());assert!(CueBitmap::rgba8(0,0,1,2,6,source.slice(0..9).unwrap()).is_err());
        assert!(CueBitmap::rgba8(0,0,1,1,4,source.clone()).is_err());assert!(CueBitmap::rgba8(0,0,0,1,4,source.clone()).is_err());
        assert_eq!(CueBitmap::rgba8(usize::MAX,0,1,1,4,source.clone()).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(CueBitmap::rgba8(MAX_CANVAS_EDGE,0,1,1,4,source).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
}
