//! Sample-accurate trim of a finite decoded stream. No allocation, time conversion or resampling.
use crate::{Epoch, ErrorKind, MediaError, Result, TimeBase, Timestamp};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeptSamples {
    pub epoch: Epoch,
    pub source_start: u64,
    pub audible_start: u64,
    pub offset_in_block: u64,
    pub count: u64,
    pub start_pts: Option<Timestamp>,
    pub end_pts: Option<Timestamp>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrimResult { Empty, UnknownTrim, Keep(KeptSamples) }
#[derive(Clone, Copy, Debug)]
pub struct SampleTrim {
    epoch: Epoch, base: TimeBase, total: u64,
    priming: Option<u64>, padding: Option<u64>, origin: Option<i64>,
}
fn bad(m:&'static str)->MediaError { MediaError::new(ErrorKind::InvalidData,m) }
fn overflow()->MediaError { MediaError::new(ErrorKind::Overflow,"sample trim range exceeds representation") }
impl SampleTrim {
    /// Total includes priming/padding. Origin is the PTS of decoded sample zero in units 1/rate.
    pub fn new(epoch:Epoch, rate:u32, total:u64, priming:Option<u64>, padding:Option<u64>, origin_ticks:Option<i64>)->Result<Self>{
        let base=TimeBase::new(1,rate)?;
        if priming.is_some_and(|p|p>total) || padding.is_some_and(|p|p>total) {return Err(bad("trim bound exceeds decoded length"));}
        if let (Some(p),Some(q))=(priming,padding) {if p>total-q{return Err(bad("priming overlaps padding"));}}
        Ok(Self{epoch,base,total,priming,padding,origin:origin_ticks})
    }
    fn stamp(&self,index:u64)->Result<Option<Timestamp>> {
        let Some(start)=self.origin else{return Ok(None)};
        let tick=i64::try_from(i128::from(start)+i128::from(index)).map_err(|_|overflow())?;
        Ok(Some(Timestamp::new(tick,self.base)))
    }
    pub fn intersect(&self,epoch:Epoch,first:u64,count:u64)->Result<TrimResult>{
        if epoch!=self.epoch{return Err(MediaError::new(ErrorKind::InvalidState,"sample trim epoch mismatch"));}
        let end=first.checked_add(count).ok_or_else(overflow)?;
        if end>self.total{return Err(bad("block exceeds decoded length"));}
        let lo=first.max(self.priming.unwrap_or(0));let hi=end.min(self.total-self.padding.unwrap_or(0));
        if lo>=hi {return Ok(TrimResult::Empty);}
        let (Some(priming),Some(_))=(self.priming,self.padding) else{return Ok(TrimResult::UnknownTrim)};
        Ok(TrimResult::Keep(KeptSamples{epoch,source_start:lo,audible_start:lo-priming,
            offset_in_block:lo-first,count:hi-lo,start_pts:self.stamp(lo)?,end_pts:self.stamp(hi)?}))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn ep()->Epoch{Epoch(7)}
    #[test]
    fn exact_boundaries_timestamps_and_negative_origin() {
        let plan=SampleTrim::new(ep(),44_100,10,Some(3),Some(2),Some(-4)).unwrap();
        let base=TimeBase::new(1,44_100).unwrap();
        assert_eq!(plan.intersect(ep(),0,3),Ok(TrimResult::Empty));
        assert_eq!(plan.intersect(ep(),8,2),Ok(TrimResult::Empty));
        let TrimResult::Keep(k)=plan.intersect(ep(),2,7).unwrap() else{panic!()};
        assert_eq!((k.source_start,k.audible_start,k.offset_in_block,k.count),(3,0,1,5));
        assert_eq!((k.start_pts,k.end_pts),(Some(Timestamp::new(-1,base)),Some(Timestamp::new(4,base))));
        let TrimResult::Keep(t)=plan.intersect(ep(),7,1).unwrap() else{panic!()};assert_eq!((t.audible_start,t.count),(4,1));
    }
    #[test]
    fn unknown_delay_unknown_padding_and_missing_pts_are_not_zero() {
        let p=SampleTrim::new(ep(),48000,8,None,Some(2),None).unwrap();
        assert_eq!(p.intersect(ep(),6,2),Ok(TrimResult::Empty));assert_eq!(p.intersect(ep(),0,3),Ok(TrimResult::UnknownTrim));
        let q=SampleTrim::new(ep(),48000,8,Some(3),None,None).unwrap();
        assert_eq!(q.intersect(ep(),0,3),Ok(TrimResult::Empty));assert_eq!(q.intersect(ep(),3,5),Ok(TrimResult::UnknownTrim));
        let known=SampleTrim::new(ep(),48000,8,Some(0),Some(0),None).unwrap();
        let TrimResult::Keep(k)=known.intersect(ep(),0,8).unwrap() else{panic!()};assert_eq!((k.count,k.start_pts,k.end_pts),(8,None,None));
    }
    #[test]
    fn arithmetic_limits_and_bad_input() {
        assert!(SampleTrim::new(ep(),0,8,None,None,None).is_err());assert!(SampleTrim::new(ep(),1,8,Some(7),Some(2),None).is_err());
        assert!(SampleTrim::new(ep(),1,8,Some(9),None,None).is_err());
        let big=SampleTrim::new(ep(),1,u64::MAX,Some(0),Some(0),Some(i64::MIN)).unwrap();
        let TrimResult::Keep(k)=big.intersect(ep(),u64::MAX-1,1).unwrap() else{panic!()};assert_eq!(k.end_pts.unwrap().ticks(),i64::MAX);
        assert_eq!(big.intersect(ep(),u64::MAX,1).unwrap_err().kind,ErrorKind::Overflow);
        let p=SampleTrim::new(ep(),1,8,Some(0),Some(0),Some(i64::MAX)).unwrap();
        assert_eq!(p.intersect(ep(),0,1).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(p.intersect(ep(),9,0).unwrap_err().kind,ErrorKind::InvalidData);
        assert_eq!(p.intersect(Epoch(8),0,0).unwrap_err().kind,ErrorKind::InvalidState);
    }
    #[test]
    fn matches_individually_classified_samples_for_every_small_block() {
        for total in 0..=10u64 {for pre in 0..=total {for post in 0..=total-pre {
            let p=SampleTrim::new(ep(),44100,total,Some(pre),Some(post),None).unwrap();
            for first in 0..=total {for end in first..=total {
                let xs:Vec<_>=(first..end).filter(|i|*i>=pre && *i<total-post).collect();
                match p.intersect(ep(),first,end-first).unwrap(){
                    TrimResult::Empty=>assert!(xs.is_empty()),
                    TrimResult::Keep(k)=>{assert_eq!(xs.first(),Some(&k.source_start));assert_eq!(k.count,xs.len() as u64);assert_eq!(k.offset_in_block,k.source_start-first);assert_eq!(k.audible_start,k.source_start-pre);},
                    TrimResult::UnknownTrim=>panic!("known metadata"),
                }
            }}
        }}}
    }
}
