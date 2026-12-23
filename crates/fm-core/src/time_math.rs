//! Exact signed timestamp algebra for a shared epoch/origin. Epoch validation is the caller's job.
use crate::{ErrorKind, MediaError, Result, Rounding, TimeBase, Timestamp};
fn overflow()->MediaError{MediaError::new(ErrorKind::Overflow,"timestamp arithmetic overflow")}
fn gcd(mut a:u32,mut b:u32)->u32{while b!=0{let r=a%b;a=b;b=r;}a}
fn split(x:Timestamp,to:TimeBase)->Result<(i128,i128)>{
    let n=i128::from(x.ticks()).checked_mul(i128::from(x.base().num()))
        .and_then(|v|v.checked_mul(i128::from(to.den()))).ok_or_else(overflow)?;
    let d=i128::from(x.base().den())*i128::from(to.num());
    Ok((n/d,n%d))
}
fn combine(a:Option<Timestamp>,b:Option<Timestamp>,to:TimeBase,mode:Rounding,subtract:bool)->Result<Option<Timestamp>>{
    let (Some(a),Some(b))=(a,b) else{return Ok(None)};
    let (qa,ra)=split(a,to)?;let(qb,rb)=split(b,to)?;
    let ad=a.base().den();let bd=b.base().den();let g=gcd(ad,bd);
    let fa=i128::from(bd/g);let fb=i128::from(ad/g);
    let d=(i128::from(to.num())*i128::from(ad)).checked_mul(fa).ok_or_else(overflow)?;
    let left=ra.checked_mul(fa).ok_or_else(overflow)?;
    let right=rb.checked_mul(fb).ok_or_else(overflow)?;
    let (whole,frac)=if subtract{(qa.checked_sub(qb),left.checked_sub(right))}else{(qa.checked_add(qb),left.checked_add(right))};
    let frac=frac.ok_or_else(overflow)?;
    let low=whole.ok_or_else(overflow)?.checked_add(frac.div_euclid(d)).ok_or_else(overflow)?;
    let rem=frac.rem_euclid(d);
    let up=rem!=0 && match mode{
        Rounding::Floor=>false, Rounding::Ceil=>true, Rounding::TowardZero=>low<0,
        Rounding::NearestTiesAway=>rem>d-rem || (rem==d-rem && low>=0),
    };
    let tick=low.checked_add(if up{1}else{0}).ok_or_else(overflow)?;
    Ok(Some(Timestamp::new(i64::try_from(tick).map_err(|_|overflow())?,to)))
}
pub fn add(a:Option<Timestamp>,b:Option<Timestamp>,to:TimeBase,mode:Rounding)->Result<Option<Timestamp>>{combine(a,b,to,mode,false)}
pub fn sub(a:Option<Timestamp>,b:Option<Timestamp>,to:TimeBase,mode:Rounding)->Result<Option<Timestamp>>{combine(a,b,to,mode,true)}
#[cfg(test)]
mod tests{
    use super::*;
    fn tb(n:u32,d:u32)->TimeBase{TimeBase::new(n,d).unwrap()}
    fn s(x:i64,n:u32,d:u32)->Option<Timestamp>{Some(Timestamp::new(x,tb(n,d)))}
    #[test]
    fn single_rounding_unknown_and_signed_differences(){
        let t=tb(1,1);let a=s(1,1,3);let b=s(1,1,3);
        assert_eq!(add(a,b,t,Rounding::NearestTiesAway),Ok(s(1,1,1)));
        assert_eq!(sub(s(-1,1,4),s(1,1,4),t,Rounding::NearestTiesAway),Ok(s(-1,1,1)));
        assert_eq!(sub(a,a,t,Rounding::Floor),Ok(s(0,1,1)));assert_eq!(sub(None,b,t,Rounding::Floor),Ok(None));
        assert_eq!(add(a,None,t,Rounding::Ceil),Ok(None));
    }
    #[test]
    fn extreme_values_cancel_before_narrowing(){
        let fine=tb(1,u32::MAX);let huge=s(i64::MIN,u32::MAX,1);
        assert_eq!(sub(huge,huge,fine,Rounding::Floor),Ok(Some(Timestamp::new(0,fine))));
        assert_eq!(add(huge,huge,fine,Rounding::Ceil).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(sub(s(i64::MAX,1,1),s(i64::MAX-1,1,1),fine,Rounding::Floor),Ok(Some(Timestamp::new(i64::from(u32::MAX),fine))));
    }
    #[test]
    fn final_rounding_controls_i64_overflow(){
        let t=tb(1,1);let half=s(1,1,2);
        assert_eq!(add(s(i64::MAX,1,1),half,t,Rounding::Floor),Ok(s(i64::MAX,1,1)));
        assert_eq!(add(s(i64::MAX,1,1),half,t,Rounding::NearestTiesAway).unwrap_err().kind,ErrorKind::Overflow);
        assert_eq!(sub(s(i64::MIN,1,1),half,t,Rounding::TowardZero),Ok(s(i64::MIN,1,1)));
        assert_eq!(sub(s(i64::MIN,1,1),half,t,Rounding::Floor).unwrap_err().kind,ErrorKind::Overflow);
    }
    #[test]
    fn matches_direct_small_rational_oracle(){
        let target=tb(3,7);
        for a in -7i64..=7 {for b in -5i64..=5 {for ad in 1u32..=5 {for bd in 1u32..=4 {for minus in [false,true] {
            let sb=if minus{-1}else{1};let n=(a*2*i64::from(bd)+sb*b*3*i64::from(ad))*7;
            let d=i64::from(ad)*i64::from(bd)*3;
            for (mode,want) in [(Rounding::TowardZero,n/d),(Rounding::Floor,n.div_euclid(d)),(Rounding::Ceil,-(-n).div_euclid(d)),(Rounding::NearestTiesAway,n.signum()*((2*n.abs()+d)/(2*d)))]{
                assert_eq!(combine(s(a,2,ad),s(b,3,bd),target,mode,minus),Ok(Some(Timestamp::new(want,target))));
            }
        }}}}}
    }
}
