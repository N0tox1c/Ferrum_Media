//! Provider-supplied descriptions, NOT verified licensing, build provenance,
//! runtime permissions, enabled-feature attestation or measured seek support.
use crate::{ErrorKind, MediaError, Result};
pub const MAX_FEATURES:usize=64;
pub const MAX_FEATURE_BYTES:usize=64;
pub const MAX_LICENSE_BYTES:usize=512;
pub const MAX_IDENTITY_BYTES:usize=128;
fn bad(m:&'static str)->MediaError{MediaError::new(ErrorKind::InvalidData,m)}
fn limit(m:&'static str)->MediaError{MediaError::new(ErrorKind::ResourceLimit,m)}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum SeekNeed{Unknown,NotRequired,Required}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum IoDeclaration{Unknown,NotApplicable,Input(SeekNeed),Output(SeekNeed),Duplex{input:SeekNeed,output:SeekNeed}}
#[derive(Clone,Debug,Eq,PartialEq)]
pub struct ProviderDeclaration{
    provider_version:Option<String>,build_id:Option<String>,license_expression:Option<String>,
    compiled_features:Option<Vec<String>>,io:IoDeclaration,
}
fn copy(s:&str)->Result<String>{let mut out=String::new();out.try_reserve_exact(s.len()).map_err(|_|limit("provider metadata allocation"))?;out.push_str(s);Ok(out)}
fn identifier(s:&str,max:usize,build:bool)->Result<()> {
    if s.len()>max{return Err(limit("provider identifier too long"));}
    if !s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric) || !s.bytes().all(|b|b.is_ascii_alphanumeric() || matches!(b,b'.'|b'-'|b'_') || (build && matches!(b,b'+'|b':'))) {return Err(bad("invalid provider identifier"));} Ok(())
}
impl ProviderDeclaration {
    pub fn new(provider_version:Option<&str>,build_id:Option<&str>,license_expression:Option<&str>,compiled_features:Option<&[&str]>,io:IoDeclaration)->Result<Self>{
        for s in [provider_version,build_id].into_iter().flatten(){identifier(s,MAX_IDENTITY_BYTES,true)?;}
        if let Some(s)=license_expression{
            if s.len()>MAX_LICENSE_BYTES{return Err(limit("license declaration too long"));}
            if s.is_empty() || s.trim()!=s || !s.bytes().any(|b|b.is_ascii_alphanumeric()) || !s.bytes().all(|b|b.is_ascii_alphanumeric() || matches!(b,b' '|b'.'|b'-'|b'+'|b'('|b')'|b':')){return Err(bad("invalid license declaration text"));}
        }
        let compiled_features=if let Some(fs)=compiled_features{
            if fs.len()>MAX_FEATURES{return Err(limit("too many declared features"));}
            for (i,&f) in fs.iter().enumerate(){identifier(f,MAX_FEATURE_BYTES,false)?;if fs[..i].contains(&f){return Err(bad("duplicate declared feature"));}}
            let mut list=Vec::new();list.try_reserve_exact(fs.len()).map_err(|_|limit("feature metadata allocation"))?;
            for &f in fs{list.push(copy(f)?);}list.sort_unstable();Some(list)
        }else{None};
        Ok(Self{provider_version:provider_version.map(copy).transpose()?,build_id:build_id.map(copy).transpose()?,license_expression:license_expression.map(copy).transpose()?,compiled_features,io})
    }
    pub fn provider_version(&self)->Option<&str>{self.provider_version.as_deref()}
    pub fn build_id(&self)->Option<&str>{self.build_id.as_deref()}
    pub fn license_expression(&self)->Option<&str>{self.license_expression.as_deref()}
    pub fn compiled_features(&self)->Option<&[String]>{self.compiled_features.as_deref()}
    pub fn io(&self)->IoDeclaration{self.io}
}
#[cfg(test)]
mod tests{
    use super::*;
    use crate::registry::{Capability,MediaKind,Operation,Provider,Availability,RegistryBuilder};
    fn cap(id:&str)->Capability{Capability::new(id.into(),"fixture".into(),vec![],MediaKind::Audio,Operation::Decode,Provider::NativeRust,"api-1".into(),4,Availability::Planned).unwrap()}
    fn d(fs:Option<&[&str]>)->Result<ProviderDeclaration>{ProviderDeclaration::new(Some("1.2.3+test"),Some("local:revision-2"),Some("(MIT OR Apache-2.0)"),fs,IoDeclaration::NotApplicable)}
    #[test] fn frozen_snapshot_is_sorted_owned_and_does_not_change_availability(){
        let local=String::from("simd");let a=cap("a").with_provenance(d(Some(&[local.as_str(),"cpu"])).unwrap());drop(local);
        let b=cap("b"); let mut x=RegistryBuilder::new();x.register(b.clone()).unwrap();x.register(a.clone()).unwrap();let mut y=RegistryBuilder::new();y.register(a).unwrap();y.register(b).unwrap();let x=x.freeze();let y=y.freeze();
        assert_eq!(x.list(),y.list());let c=&x.list()[0];assert_eq!(c.id(),"a");assert_eq!(c.version(),"api-1");
        let p=c.provenance().unwrap();assert_eq!(p.provider_version(),Some("1.2.3+test"));assert_eq!(p.build_id(),Some("local:revision-2"));assert_eq!(p.license_expression(),Some("(MIT OR Apache-2.0)"));
        assert_eq!(p.compiled_features().unwrap().iter().map(String::as_str).collect::<Vec<_>>(),vec!["cpu","simd"]);assert!(x.list()[1].provenance().is_none());assert_eq!(c.availability(),Availability::Planned);
        assert!(x.select("fixture",MediaKind::Audio,Operation::Decode,None).is_err());
    }
    #[test]fn unknown_empty_and_per_direction_seek_are_distinct(){
        let p=d(None).unwrap();assert!(p.compiled_features().is_none());assert_eq!(p.io(),IoDeclaration::NotApplicable);
        assert!(d(Some(&[])).unwrap().compiled_features().unwrap().is_empty());
        let both=IoDeclaration::Duplex{input:SeekNeed::Required,output:SeekNeed::NotRequired};
        for io in [both,IoDeclaration::Unknown,IoDeclaration::Input(SeekNeed::Unknown)]{let p=ProviderDeclaration::new(None,None,None,None,io).unwrap();assert_eq!(p.io(),io);assert!(p.license_expression().is_none());}
    }
    #[test]fn rejects_duplicate_invalid_and_overlong_declarations(){
        assert_eq!(d(Some(&["a","a"])).unwrap_err().kind,ErrorKind::InvalidData);assert_eq!(d(Some(&["x";MAX_FEATURES+1])).unwrap_err().kind,ErrorKind::ResourceLimit);
        let over="x".repeat(MAX_FEATURE_BYTES+1);assert_eq!(d(Some(&[&over])).unwrap_err().kind,ErrorKind::ResourceLimit);
        for f in ["","a/b","foo\nbar","../x"]{assert!(d(Some(&[f])).is_err());}
        for id in [""," x","x\0y"]{assert!(ProviderDeclaration::new(Some(id),None,None,None,IoDeclaration::Unknown).is_err());}
        for license in ["", "MIT\nOR X", " MIT", "<MIT>"]{assert!(ProviderDeclaration::new(None,None,Some(license),None,IoDeclaration::Unknown).is_err());}
        let over="a".repeat(MAX_LICENSE_BYTES+1);assert_eq!(ProviderDeclaration::new(None,None,Some(&over),None,IoDeclaration::Unknown).unwrap_err().kind,ErrorKind::ResourceLimit);
    }
    #[test]fn license_is_opaque_and_features_have_canonical_order(){
        let p=ProviderDeclaration::new(None,None,Some("DocumentRef-project:LicenseRef-local"),None,IoDeclaration::Unknown).unwrap();assert_eq!(p.license_expression(),Some("DocumentRef-project:LicenseRef-local"));
        assert_eq!(d(Some(&["foo","bar"])).unwrap(),d(Some(&["bar","foo"])).unwrap());
    }
}
