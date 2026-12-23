//! Unit-rate, monotone cut list in a single explicit time base. No implicit retiming.
use crate::{Epoch, ErrorKind, MediaError, Result, TimeBase, Timestamp};
use crate::timeline::{DurationTicks, EpochTime};

pub const MAX_EDIT_SEGMENTS: usize = 1024;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditMap { UnknownTimestamp, Gap, Mapped(EpochTime) }
#[derive(Debug)]
struct Segment { epoch:Epoch, src:i64, src_last:i64, dst:i64, dst_last:i64 }
#[derive(Debug)]
pub struct EditList { base:TimeBase, output:Epoch, segments:Vec<Segment> }
fn bad(m:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidData,m)}
fn ov()->MediaError {MediaError::new(ErrorKind::Overflow,"edit timestamp exceeds i64")}
fn limit()->MediaError {MediaError::new(ErrorKind::ResourceLimit,"edit segment limit")}
fn wrong_epoch()->MediaError {MediaError::new(ErrorKind::InvalidState,"epoch not present in this edit mapping")}

impl EditList {
    pub fn new(base:TimeBase, output_epoch:Epoch)->Self {Self{base,output:output_epoch,segments:Vec::new()}}
    pub const fn base(&self)->TimeBase{self.base}
    pub const fn output_epoch(&self)->Epoch{self.output}
    pub fn len(&self)->usize{self.segments.len()}
    pub fn is_empty(&self)->bool{self.segments.is_empty()}
    /// Both half-open spans have the same strictly positive length. Store the last included
    /// tick instead of the exclusive end, so that [i64::MAX,i64::MAX+1) is representable.
    pub fn append(&mut self, source_epoch:Epoch, source_start:Timestamp, output_start:Timestamp, duration:DurationTicks)->Result<()> {
        if [source_start.base(),output_start.base(),duration.base()].iter().any(|b|*b!=self.base) {return Err(bad("edit time bases differ"));}
        let len=duration.ticks(); if len<=0 {return Err(bad("empty edit segment"));}
        if self.segments.len()>=MAX_EDIT_SEGMENTS {return Err(limit());}
        let (src,dst)=(source_start.ticks(),output_start.ticks());
        let src_last=src.checked_add(len-1).ok_or_else(ov)?;
        let dst_last=dst.checked_add(len-1).ok_or_else(ov)?;
        if let Some(prev)=self.segments.last() {
            if dst<=prev.dst_last {return Err(bad("overlapping or unordered output edits"));}
            if source_epoch<prev.epoch || (source_epoch==prev.epoch && src<=prev.src_last) {
                return Err(bad("source edits must advance within ordered epochs"));
            }
        }
        self.segments.try_reserve(1).map_err(|_|limit())?;
        self.segments.push(Segment{epoch:source_epoch,src,src_last,dst,dst_last}); Ok(())
    }
    fn mapped(&self,epoch:Epoch,tick:i64,from:i64,to:i64)->Result<EditMap> {
        let n=i128::from(to)+(i128::from(tick)-i128::from(from));
        let stamp=Timestamp::new(i64::try_from(n).map_err(|_|ov())?,self.base);
        Ok(EditMap::Mapped(EpochTime{epoch,stamp:Some(stamp)}))
    }
    fn tick(&self, stamp:Timestamp)->Result<i64> {
        if stamp.base()==self.base {Ok(stamp.ticks())} else {Err(bad("edit time bases differ"))}
    }
    /// Forward map: a removed source tick is a Gap, not a guessed presentation PTS.
    pub fn map_source(&self, source:EpochTime)->Result<EditMap> {
        let first=self.segments.partition_point(|s|s.epoch<source.epoch);
        if self.segments.get(first).map(|s|s.epoch)!=Some(source.epoch) {return Err(wrong_epoch());}
        let Some(stamp)=source.stamp else{return Ok(EditMap::UnknownTimestamp)};
        let t=self.tick(stamp)?;
        let rest=&self.segments[first..];
        let count=rest.partition_point(|s|s.epoch==source.epoch && s.src<=t);
        if count==0 {return Ok(EditMap::Gap);}
        let s=&rest[count-1]; if t>s.src_last {return Ok(EditMap::Gap);}
        self.mapped(self.output,t,s.src,s.dst)
    }
    /// Lookup an output tick (e.g. at seek), preserving the source epoch.
    pub fn map_output(&self, output:EpochTime)->Result<EditMap> {
        if output.epoch!=self.output {return Err(wrong_epoch());}
        let Some(stamp)=output.stamp else{return Ok(EditMap::UnknownTimestamp)};
        let t=self.tick(stamp)?;
        let count=self.segments.partition_point(|s|s.dst<=t);
        if count==0 {return Ok(EditMap::Gap);}
        let s=&self.segments[count-1]; if t>s.dst_last {return Ok(EditMap::Gap);}
        self.mapped(s.epoch,t,s.dst,s.src)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn base()->TimeBase{TimeBase::new(1,1000).unwrap()}
    fn t(n:i64)->Timestamp{Timestamp::new(n,base())}
    fn at(ep:u64,n:i64)->EpochTime{EpochTime{epoch:Epoch(ep),stamp:Some(t(n))}}
    fn add(l:&mut EditList,ep:u64,src:i64,dst:i64,len:i64)->Result<()> {l.append(Epoch(ep),t(src),t(dst),DurationTicks::new(len,base())?)}
    #[test]
    fn cut_boundaries_holes_and_epoch_reuse() {
        let mut l=EditList::new(base(),Epoch(9));
        add(&mut l,1,-10,0,3).unwrap();add(&mut l,1,4,3,2).unwrap();add(&mut l,2,-10,8,2).unwrap();
        assert_eq!(l.map_source(at(1,-8)),Ok(EditMap::Mapped(at(9,2))));
        assert_eq!(l.map_source(at(1,-7)),Ok(EditMap::Gap));
        assert_eq!(l.map_output(at(9,3)),Ok(EditMap::Mapped(at(1,4))));
        for x in [-1,5,6,7,10] {assert_eq!(l.map_output(at(9,x)),Ok(EditMap::Gap));}
        assert_eq!(l.map_source(at(2,-10)),Ok(EditMap::Mapped(at(9,8))));
        assert_eq!(l.map_output(at(9,9)),Ok(EditMap::Mapped(at(2,-9))));
        assert_eq!(l.map_source(EpochTime{epoch:Epoch(1),stamp:None}),Ok(EditMap::UnknownTimestamp));
        assert_eq!(l.map_output(EpochTime{epoch:Epoch(9),stamp:None}),Ok(EditMap::UnknownTimestamp));
        assert_eq!(l.map_source(at(3,0)).unwrap_err().kind,ErrorKind::InvalidState);
        assert_eq!(l.map_output(at(3,0)).unwrap_err().kind,ErrorKind::InvalidState);
    }
    #[test]
    fn lookup_equals_linear_point_oracle() {
        let mut l=EditList::new(base(),Epoch(19));let mut pairs=Vec::new();
        for i in 0..48i64 {
            let epoch=1+(i/16) as u64;let source=(i%16)*7-55;let output=i*8-93;let len=1+i%5;
            add(&mut l,epoch,source,output,len).unwrap();
            for k in 0..len {pairs.push((at(epoch,source+k),at(19,output+k)));}
        }
        for n in -110..330 {
            let o=at(19,n);assert_eq!(l.map_output(o).unwrap(),pairs.iter().find(|p|p.1==o).map_or(EditMap::Gap,|p|EditMap::Mapped(p.0)));
            for e in 1..=3 {let s=at(e,n);assert_eq!(l.map_source(s).unwrap(),pairs.iter().find(|p|p.0==s).map_or(EditMap::Gap,|p|EditMap::Mapped(p.1)));}
        }
    }
    #[test]
    fn invalid_append_is_atomic_and_uses_no_implicit_rescale() {
        let mut l=EditList::new(base(),Epoch(7));add(&mut l,3,0,1,3).unwrap();
        for (e,s,d,n) in [(3,2,4,1),(3,3,3,1),(2,9,9,1),(4,9,9,0)] {assert_eq!(add(&mut l,e,s,d,n).unwrap_err().kind,ErrorKind::InvalidData);}
        let other=Timestamp::new(1,TimeBase::new(1,1).unwrap());
        assert!(l.append(Epoch(4),other,t(99),DurationTicks::new(1,base()).unwrap()).is_err());
        assert!(l.map_source(EpochTime{epoch:Epoch(3),stamp:Some(other)}).is_err());
        assert_eq!(add(&mut l,4,i64::MAX,9,2).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(add(&mut l,4,9,i64::MAX,2).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(l.len(),1);
    }
    #[test]
    fn extrema_and_hard_limit() {
        let mut extreme=EditList::new(base(),Epoch(4));add(&mut extreme,2,i64::MIN,i64::MAX,1).unwrap();
        assert_eq!(extreme.map_source(at(2,i64::MIN)),Ok(EditMap::Mapped(at(4,i64::MAX))));
        assert_eq!(extreme.map_output(at(4,i64::MAX)),Ok(EditMap::Mapped(at(2,i64::MIN))));
        let mut l=EditList::new(base(),Epoch(0));assert!(l.is_empty());assert_eq!(l.map_output(at(0,0)),Ok(EditMap::Gap));
        for i in 0..MAX_EDIT_SEGMENTS {add(&mut l,0,i as i64,i as i64,1).unwrap();}
        assert_eq!(add(&mut l,0,2000,2000,1).unwrap_err().kind,ErrorKind::ResourceLimit);assert_eq!(l.len(),MAX_EDIT_SEGMENTS);
    }
}
