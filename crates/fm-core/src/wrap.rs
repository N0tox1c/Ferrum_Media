//! Reconstruct nearest signed timestamp. Caller must know distance is less than
//! half a cycle. Larger jumps are not detectable; reset the epoch explicitly.
use crate::{Epoch, ErrorKind, MediaError, TimeBase, Timestamp};
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WrapError { AmbiguousHalfRange, Media(MediaError) }
impl From<MediaError> for WrapError { fn from(e:MediaError)->Self { Self::Media(e) } }
impl std::fmt::Display for WrapError {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result { match self {
        Self::AmbiguousHalfRange=>f.write_str("timestamp lies exactly half a wrap from the anchor"),
        Self::Media(e)=>std::fmt::Display::fmt(e,f),
    }}
}
impl std::error::Error for WrapError {}
fn err(k:ErrorKind,m:&'static str)->WrapError { MediaError::new(k,m).into() }

#[derive(Clone, Debug)]
pub struct TickUnwrapper { epoch:Epoch, base:TimeBase, bits:u8, modulus:u64, last:Option<i64> }
impl TickUnwrapper {
    pub fn new(epoch:Epoch,base:TimeBase,bits:u8,anchor:Option<Timestamp>)->Result<Self,WrapError>{
        if !(1..=63).contains(&bits){return Err(err(ErrorKind::InvalidData,"wrap width must be 1..=63"));}
        if anchor.is_some_and(|s|s.base()!=base){return Err(err(ErrorKind::InvalidData,"wrap anchor time base differs"));}
        Ok(Self{epoch,base,bits,modulus:1u64<<bits,last:anchor.map(Timestamp::ticks)})
    }
    pub const fn epoch(&self)->Epoch{self.epoch}
    pub const fn bits(&self)->u8{self.bits}
    pub fn last(&self)->Option<Timestamp>{self.last.map(|n|Timestamp::new(n,self.base))}
    /// Allows backwards deltas; never repairs discontinuities implicitly.
    pub fn observe(&mut self, epoch:Epoch, raw:u64)->Result<Timestamp,WrapError>{
        if epoch!=self.epoch{return Err(err(ErrorKind::InvalidState,"stale timestamp epoch"));}
        if raw>=self.modulus{return Err(err(ErrorKind::InvalidData,"raw timestamp exceeds wrap width"));}
        let n=if let Some(last)=self.last {
            let m=i128::from(self.modulus);let l=i128::from(last);
            let forward=(i128::from(raw)-l.rem_euclid(m)).rem_euclid(m);
            if forward==m/2{return Err(WrapError::AmbiguousHalfRange);}
            let delta=if forward<m/2{forward}else{forward-m};
            i64::try_from(l+delta).map_err(|_|err(ErrorKind::Overflow,"unwrapped timestamp outside i64"))?
        }else{i64::try_from(raw).map_err(|_|err(ErrorKind::Overflow,"raw timestamp outside i64"))?};
        self.last=Some(n);Ok(Timestamp::new(n,self.base))
    }
    pub fn reset(&mut self,anchor:Option<Timestamp>)->Result<Epoch,WrapError>{
        let next=self.epoch.next()?;let fresh=Self::new(next,self.base,self.bits,anchor)?;
        *self=fresh;Ok(next)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn b()->TimeBase{TimeBase::new(1,90000).unwrap()}
    fn ts(n:i64)->Timestamp{Timestamp::new(n,b())}
    #[test]
    fn actual_33bit_pts_wrap_and_backward_reorder() {
        let ep=Epoch(8);let m=1u64<<33;let mut w=TickUnwrapper::new(ep,b(),33,None).unwrap();
        for (raw,want) in [(m-2,m as i64-2),(1,m as i64+1),(0,m as i64),(m-1,m as i64-1)]{
            assert_eq!(w.observe(ep,raw),Ok(ts(want)));
        }
        let new=w.reset(Some(ts(-2))).unwrap();assert_eq!(new,Epoch(9));
        assert!(w.observe(ep,0).is_err());assert_eq!(w.last(),Some(ts(-2)));
        assert_eq!(w.observe(new,m-1),Ok(ts(-1)));assert_eq!(w.observe(new,0),Ok(ts(0)));
    }
    #[test]
    fn exhaustive_small_width_matches_enumerated_nearest_coordinate() {
        let ep=Epoch(0);
        for bits in 1u8..=5 {let m=1i64<<bits;
            for anchor in -40i64..=40 {for raw in 0..m {
                let xs:Vec<_>=(anchor-m/2..=anchor+m/2).filter(|x|x.rem_euclid(m)==raw).collect();
                let mut w=TickUnwrapper::new(ep,b(),bits,Some(ts(anchor))).unwrap();
                match xs.as_slice(){[x]=>assert_eq!(w.observe(ep,raw as u64),Ok(ts(*x))),
                    [_,_]=>{assert_eq!(w.observe(ep,raw as u64),Err(WrapError::AmbiguousHalfRange));assert_eq!(w.last(),Some(ts(anchor)));},
                    _=>panic!("invalid oracle")}
            }}
        }
    }
    #[test]
    fn max_width_range_overflow_and_failed_resets_are_transactional() {
        let ep=Epoch(1);let m=1u64<<63;let mut w=TickUnwrapper::new(ep,b(),63,None).unwrap();
        assert_eq!(w.observe(ep,m-1),Ok(ts(i64::MAX)));
        assert!(matches!(w.observe(ep,0),Err(WrapError::Media(e)) if e.kind==ErrorKind::Overflow));
        assert!(w.observe(ep,m).is_err());assert_eq!(w.last(),Some(ts(i64::MAX)));
        assert!(w.reset(Some(Timestamp::new(0,TimeBase::new(1,1).unwrap()))).is_err());assert_eq!(w.epoch(),ep);
        let ep=w.reset(Some(ts(i64::MIN))).unwrap();assert!(matches!(w.observe(ep,m-1),Err(WrapError::Media(e)) if e.kind==ErrorKind::Overflow));
        assert_eq!(w.last(),Some(ts(i64::MIN)));assert_eq!(w.observe(ep,1),Ok(ts(i64::MIN+1)));
    }
    #[test]
    fn invalid_config_and_epoch_exhaustion() {
        for bits in [0,64,255]{assert!(TickUnwrapper::new(Epoch(1),b(),bits,None).is_err());}
        let ep=Epoch(u64::MAX);let mut w=TickUnwrapper::new(ep,b(),1,Some(ts(-1))).unwrap();
        assert!(w.reset(None).is_err());assert_eq!(w.epoch(),ep);assert_eq!(w.last(),Some(ts(-1)));
        assert_eq!(w.observe(ep,1),Ok(ts(-1)));assert_eq!(w.observe(ep,0),Err(WrapError::AmbiguousHalfRange));
    }
}
