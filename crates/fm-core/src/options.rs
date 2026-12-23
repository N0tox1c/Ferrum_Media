//! Bounded codec option schemas for compiled-in providers. Descriptors are not codec availability.
use crate::{ErrorKind, MediaError, Result};
use std::cmp::Ordering;
pub const MAX_OPTIONS:usize=64;
pub const MAX_CHOICES:usize=32;
pub const MAX_NAME:usize=128;
fn invalid(m:&'static str)->MediaError {MediaError::new(ErrorKind::InvalidData,m)}
fn limit(m:&'static str)->MediaError {MediaError::new(ErrorKind::ResourceLimit,m)}
fn name(s:&str)->Result<()> {
    if s.len()>MAX_NAME {return Err(limit("option identifier too long"));}
    if !s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric) || !s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'_'|b'.'|b'-')) {return Err(invalid("bad option identifier"));} Ok(())
}
/// Exact signed ratio. Numerator i32 and positive denominator u32 ensure both
/// cross-products fit i64, including i32::MIN. Stored snapshots are reduced.
pub type Ratio=(i32,u32);
fn cmp(a:Ratio,b:Ratio)->Ordering {(i64::from(a.0)*i64::from(b.1)).cmp(&(i64::from(b.0)*i64::from(a.1)))}
fn reduced((n,d):Ratio)->Result<Ratio>{
    if d==0{return Err(invalid("zero ratio denominator"));}
    let (mut a,mut b)=(n.unsigned_abs(),d);while b!=0{let r=a%b;a=b;b=r;}
    Ok(((i64::from(n)/i64::from(a)) as i32,d/a))
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Value<'a>{Int(i64),Bool(bool),Choice(&'a str),Ratio(Ratio)}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Domain{Int{min:i64,max:i64},Bool,Choice(&'static [&'static str]),Ratio{min:Ratio,max:Ratio}}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Presence{Required,Optional,Default(Value<'static>)}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Spec{pub key:&'static str,pub domain:Domain,pub presence:Presence}
impl Domain {
    fn validate(self)->Result<()>{match self{
        Self::Int{min,max} if min>max=>Err(invalid("reversed integer range")),
        Self::Ratio{min,max} if min.1==0||max.1==0||cmp(min,max)==Ordering::Greater=>Err(invalid("invalid rational bounds")),
        Self::Choice(xs)=>{
            if xs.is_empty(){return Err(invalid("empty choice domain"));}if xs.len()>MAX_CHOICES{return Err(limit("choice limit"));}
            for (i,s) in xs.iter().enumerate(){name(s)?;if xs[..i].contains(s){return Err(invalid("duplicate choice"));}}Ok(())
        }, _=>Ok(())}}
    fn accept(self,v:Value<'_>)->Result<Value<'static>>{match (self,v){
        (Self::Bool,Value::Bool(b))=>Ok(Value::Bool(b)),
        (Self::Int{min,max},Value::Int(n)) if min<=n&&n<=max=>Ok(Value::Int(n)),
        (Self::Choice(xs),Value::Choice(s))=>{name(s)?;xs.iter().copied().find(|&x|x==s).map(Value::Choice).ok_or_else(||invalid("undeclared choice"))},
        (Self::Ratio{min,max},Value::Ratio(r))=>{let r=reduced(r)?;if cmp(r,min)==Ordering::Less||cmp(r,max)==Ordering::Greater {return Err(invalid("rational outside bounds"));}Ok(Value::Ratio(r))},
        _=>Err(invalid("wrong option type or out-of-range value")),
    }}
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Schema{owner:&'static str,revision:u32,specs:&'static [Spec]}
impl Schema{
    pub fn new(owner:&'static str,revision:u32,specs:&'static [Spec])->Result<Self>{
        name(owner)?; if revision==0{return Err(invalid("zero schema revision"));}if specs.len()>MAX_OPTIONS{return Err(limit("schema option limit"));}
        for (i,s) in specs.iter().enumerate(){name(s.key)?;if specs[..i].iter().any(|e|e.key==s.key){return Err(invalid("duplicate schema key"));}
            s.domain.validate()?;if let Presence::Default(v)=s.presence {let _=s.domain.accept(v)?;}
        } Ok(Self{owner,revision,specs})
    }
    pub fn owner(&self)->&'static str{self.owner}
    pub fn revision(&self)->u32{self.revision}
    pub fn specs(&self)->&'static [Spec]{self.specs}
    /// Reject the whole request on error; nothing is applied during resolution.
    pub fn resolve(&self,inputs:&[(&str,Value<'_>)])->Result<ResolvedOptions>{
        if inputs.len()>MAX_OPTIONS{return Err(limit("input option count limit"));}
        let mut slots:[Option<Value<'static>>;MAX_OPTIONS]=[None;MAX_OPTIONS];
        for &(key,v) in inputs {name(key)?;
            let idx=self.specs.iter().position(|s|s.key==key).ok_or_else(||invalid("unknown option key"))?;
            if slots[idx].is_some(){return Err(invalid("duplicate input option"));}
            slots[idx]=Some(self.specs[idx].domain.accept(v)?);
        }
        let mut entries=Vec::new();entries.try_reserve_exact(self.specs.len()).map_err(|_|limit("resolved options allocation"))?;
        for (i,s) in self.specs.iter().enumerate(){let (value,origin)=match (slots[i],s.presence){
            (Some(v),_)=>(v,Origin::Explicit), (None,Presence::Default(v))=>(s.domain.accept(v)?,Origin::Default),
            (None,Presence::Required)=>return Err(invalid("missing required option")), (None,Presence::Optional)=>continue,
        };entries.push(Entry{key:s.key,value,origin});}
        entries.sort_unstable_by_key(|e|e.key);Ok(ResolvedOptions{schema:*self,entries})
    }
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum Origin{Explicit,Default}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Entry{pub key:&'static str,pub value:Value<'static>,pub origin:Origin}
#[derive(Debug,Eq,PartialEq)]
pub struct ResolvedOptions{schema:Schema,entries:Vec<Entry>}
impl ResolvedOptions{
    pub fn schema(&self)->&Schema{&self.schema}
    pub fn entries(&self)->&[Entry]{&self.entries}
    pub fn get(&self,key:&str)->Option<&Entry>{self.entries.binary_search_by(|e|e.key.cmp(key)).ok().map(|idx|&self.entries[idx])}
    pub fn is_for(&self,s:&Schema)->bool{self.schema==*s}
}
#[cfg(test)]
mod tests{
    use super::*;
    const MODE:Spec=Spec{key:"preset",domain:Domain::Choice(&["fast","quality"]),presence:Presence::Required};
    const COUNT:Spec=Spec{key:"count",domain:Domain::Int{min:-3,max:3},presence:Presence::Default(Value::Int(-1))};
    const FLAG:Spec=Spec{key:"alpha",domain:Domain::Bool,presence:Presence::Optional};
    const SCALE:Spec=Spec{key:"scale",domain:Domain::Ratio{min:(-1,2),max:(1,1)},presence:Presence::Optional};
    fn schema()->Schema{Schema::new("codec.fixture",1,&[MODE,COUNT,FLAG,SCALE]).unwrap()}
    #[test]fn snapshot_detached_sorted_and_origins_preserved(){
        let local=String::from("fast");let s=schema();let r=s.resolve(&[("preset",Value::Choice(&local)),("scale",Value::Ratio((-2,4)))]).unwrap();drop(local);
        assert_eq!(r.entries().iter().map(|e|e.key).collect::<Vec<_>>(),vec!["count","preset","scale"]);
        assert_eq!(r.get("count").unwrap().origin,Origin::Default);assert_eq!(r.get("preset").unwrap().value,Value::Choice("fast"));
        assert_eq!(r.get("scale").unwrap().value,Value::Ratio((-1,2)));assert!(r.get("alpha").is_none());
        let r=s.resolve(&[("count",Value::Int(-1)),("preset",Value::Choice("fast"))]).unwrap();assert_eq!(r.get("count").unwrap().origin,Origin::Explicit);
    }
    #[test]fn rejects_unknown_required_duplicate_and_coercion(){
        let s=schema();let mode=("preset",Value::Choice("fast"));assert!(s.resolve(&[]).is_err());assert!(s.resolve(&[mode,mode]).is_err());
        for bad in [("unknown",Value::Bool(true)),("alpha",Value::Int(1)),("count",Value::Bool(true)),("count",Value::Int(4)),("scale",Value::Ratio((1,0))),("scale",Value::Ratio((-2,3)))]{assert!(s.resolve(&[mode,bad]).is_err());}
        assert!(s.resolve(&[("preset",Value::Choice("FAST"))]).is_err());assert_eq!(s.resolve(&[mode;MAX_OPTIONS+1]).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
    #[test]fn invalid_schemas_and_defaults_rejected(){
        assert!(Schema::new("p",1,&[MODE,MODE]).is_err());assert!(Schema::new("p",0,&[]).is_err());
        assert!(Schema::new("p",1,&[Spec{key:"x",domain:Domain::Choice(&["a","a"]),presence:Presence::Optional}]).is_err());
        assert!(Schema::new("p",1,&[Spec{key:"x",domain:Domain::Int{min:2,max:1},presence:Presence::Optional}]).is_err());
        assert!(Schema::new("p",1,&[Spec{presence:Presence::Default(Value::Int(4)),..COUNT}]).is_err());
        assert!(Schema::new("p",1,&[Spec{key:"x",domain:Domain::Ratio{min:(0,0),max:(1,1)},presence:Presence::Optional}]).is_err());
    }
    #[test]fn exact_ratios_at_integer_limits(){
        let v=Domain::Ratio{min:(i32::MIN,1),max:(i32::MAX,1)};
        assert_eq!(v.accept(Value::Ratio((i32::MIN,1u32<<31))),Ok(Value::Ratio((-1,1))));
        assert_eq!(v.accept(Value::Ratio((0,u32::MAX))),Ok(Value::Ratio((0,1))));
        assert_eq!(cmp((i32::MIN,u32::MAX),(i32::MAX,u32::MAX)),Ordering::Less);
    }
    #[test]fn snapshot_bound_to_schema_contents_and_revision(){
        let s=schema();let r=s.resolve(&[("preset",Value::Choice("quality"))]).unwrap();assert!(r.is_for(&s));
        assert!(!r.is_for(&Schema::new("codec.fixture",2,s.specs()).unwrap()));
        assert!(!r.is_for(&Schema::new("codec.fixture",1,&[MODE]).unwrap()));
        assert!(!r.is_for(&Schema::new("other",1,s.specs()).unwrap()));
    }
}
