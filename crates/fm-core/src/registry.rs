//! Draft deterministic, immutable-per-session capability metadata registry.
//! No descriptors are automatically registered and no codec/provider is implemented.
use crate::{ErrorKind, MediaError, Result};
use crate::provenance::ProviderDeclaration;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum MediaKind { Video, Audio, Subtitle, Data }
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Operation { Decode, Encode, Parse, BitstreamFilter, Demux, Mux, Filter, Capture, Output }
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Provider { NativeRust, Os, External }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Availability { Planned, Unavailable, DeclaredAvailable }

/// A declaration, not proof of implementation, compatibility, or release acceptance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Capability {
    id: String,
    canonical_name: String,
    aliases: Vec<String>,
    media: MediaKind,
    operation: Operation,
    provider: Provider,
    version: String,
    priority: i32,
    availability: Availability,
    provenance: Option<ProviderDeclaration>,
}

fn valid_id(id: &str) -> bool {
    id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric) && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b,b'_'|b'.'|b'-'))
}

impl Capability {
    #[allow(clippy::too_many_arguments)]
    pub fn new(id: String, canonical_name: String, mut aliases: Vec<String>, media: MediaKind,
        operation: Operation, provider: Provider, version: String, priority: i32,
        availability: Availability) -> Result<Self> {
        if !valid_id(&id) || !valid_id(&canonical_name) || aliases.len()>32
            || !aliases.iter().all(|x|valid_id(x)) || version.is_empty() || version.len()>128 || version.trim()!=version || version.chars().any(char::is_control) {
            return Err(MediaError::new(ErrorKind::InvalidData,"invalid capability descriptor"));
        }
        aliases.sort_unstable();
        if aliases.windows(2).any(|x|x[0]==x[1]) || aliases.binary_search(&canonical_name).is_ok() {
            return Err(MediaError::new(ErrorKind::InvalidData,"duplicate capability alias"));
        }
        Ok(Self{id,canonical_name,aliases,media,operation,provider,version,priority,availability,provenance:None})
    }
    pub fn with_provenance(mut self,decl:ProviderDeclaration)->Self{self.provenance=Some(decl);self}
    pub fn provenance(&self)->Option<&ProviderDeclaration>{self.provenance.as_ref()}
    pub fn id(&self)->&str{&self.id}
    pub fn name(&self)->&str{&self.canonical_name}
    pub fn aliases(&self)->&[String]{&self.aliases}
    pub const fn provider(&self)->Provider{self.provider}
    pub const fn availability(&self)->Availability{self.availability}
    pub const fn media(&self)->MediaKind{self.media}
    pub const fn operation(&self)->Operation{self.operation}
    pub fn version(&self)->&str{&self.version}
    fn matches_name(&self,name:&str)->bool{
        self.canonical_name==name || self.aliases.binary_search_by(|x|x.as_str().cmp(name)).is_ok()
    }
}

#[derive(Default)]
pub struct RegistryBuilder { entries: Vec<Capability> }
impl RegistryBuilder {
    pub fn new()->Self{Self::default()}
    pub fn register(&mut self,entry:Capability)->Result<()> {
        if self.entries.len()>=4096 { return Err(MediaError::new(ErrorKind::ResourceLimit,"registry entry limit")); }
        if self.entries.iter().any(|e|e.id==entry.id) { return Err(MediaError::new(ErrorKind::InvalidData,"duplicate capability id")); }
        self.entries.try_reserve(1).map_err(|_| MediaError::new(ErrorKind::ResourceLimit,"registry allocation"))?;
        self.entries.push(entry);Ok(())
    }
    pub fn freeze(mut self)->Registry {
        self.entries.sort_unstable_by(|a,b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
        Registry{entries:self.entries}
    }
}
pub struct Registry { entries: Vec<Capability> }
impl Registry {
    pub fn list(&self)->&[Capability]{&self.entries}
    /// Discover eligible declarations without knowing a codec name. No allocation,
    /// probe or promise that a corresponding factory can open this configuration.
    /// Preserves the registry priority and stable-ID tie break.
    pub fn candidates(&self, media:MediaKind, operation:Operation, provider:Option<Provider>)
        -> impl Iterator<Item=&Capability> + '_ {
        self.entries.iter().filter(move |e|e.availability==Availability::DeclaredAvailable
            && e.media==media && e.operation==operation && provider.map_or(true,|p|p==e.provider))
    }
    /// Exact canonical name or alias; never select a planned entry.
    pub fn select(&self, name:&str, media:MediaKind, operation:Operation, provider:Option<Provider>)->Result<&Capability> {
        self.candidates(media,operation,provider).find(|e|e.matches_name(name))
            .ok_or(MediaError::new(ErrorKind::Unsupported,"no declared matching capability"))
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    fn cap(id:&str,priority:i32,provider:Provider,availability:Availability)->Capability {
        Capability::new(id.into(),"fixture".into(),vec!["alias".into()],MediaKind::Audio,Operation::Decode,provider,"test".into(),priority,availability).unwrap()
    }
    #[test]fn no_planned_or_hidden_fallback() {
        let mut b=RegistryBuilder::new();
        b.register(cap("native",100,Provider::NativeRust,Availability::Planned)).unwrap();
        b.register(cap("backend",1,Provider::Os,Availability::DeclaredAvailable)).unwrap();
        let r=b.freeze();
        assert_eq!(r.select("alias",MediaKind::Audio,Operation::Decode,None).unwrap().id(),"backend");
        assert_eq!(r.select("alias",MediaKind::Audio,Operation::Decode,Some(Provider::NativeRust)).unwrap_err().kind,ErrorKind::Unsupported);
        assert!(r.select("alias",MediaKind::Audio,Operation::Encode,None).is_err());
    }
    #[test]fn tie_breaker_and_duplicate_id() {
        let mut b=RegistryBuilder::new();
        b.register(cap("b",5,Provider::NativeRust,Availability::DeclaredAvailable)).unwrap();
        b.register(cap("a",5,Provider::NativeRust,Availability::DeclaredAvailable)).unwrap();
        assert!(b.register(cap("a",4,Provider::NativeRust,Availability::Planned)).is_err());
        assert_eq!(b.freeze().select("fixture",MediaKind::Audio,Operation::Decode,None).unwrap().id(),"a");
    }

    #[test]
    fn registry_names_follow_stream_grammar_and_versions_are_printable() {
        let mk=|id:&str,name:&str,a:&str,v:&str| Capability::new(id.into(),name.into(),vec![a.into()],MediaKind::Video,
            Operation::Decode,Provider::NativeRust,v.into(),0,Availability::Planned);
        for (i,n,a,v) in [(".bad","ok","alias","v"),("id","-bad","alias","v"),("id","ok","_bad","v"),
                             ("id","ok","alias","v\n1"),("id","ok","alias"," v")] {
            assert!(mk(i,n,a,v).is_err());
        }
        assert!(mk("id.1","codec_a","codec-b","v1+dev.3").is_ok());
    }

    #[test]
    fn operation_discovery_is_name_independent_ordered_and_does_not_probe() {
        let mut b=RegistryBuilder::new();
        for (id,name,priority,availability) in [("z","second",7,Availability::DeclaredAvailable),
            ("a","first",7,Availability::DeclaredAvailable),("hidden","planned",11,Availability::Planned)] {
            b.register(Capability::new(id.into(),name.into(),vec![],MediaKind::Audio,Operation::Decode,
                Provider::NativeRust,"1".into(),priority,availability).unwrap()).unwrap();
        }
        let r=b.freeze();
        assert_eq!(r.candidates(MediaKind::Audio,Operation::Decode,None).map(Capability::name).collect::<Vec<_>>(),vec!["first","second"]);
        assert_eq!(r.candidates(MediaKind::Audio,Operation::Encode,None).count(),0);
    }
}
