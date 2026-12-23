//! In-process factory SPI. Empty by default. Metadata alone cannot open a codec.
use crate::{ErrorKind, MediaError, Result};
use crate::session::{DecodeBackend,EncodeBackend,GuardedDecoder,GuardedEncoder};
use crate::registry::{Availability, Capability, Operation, Provider, Registry, RegistryBuilder};
use crate::stream::StreamDesc;
use crate::options::{ResolvedOptions,Schema};
use crate::caps::{Assessment,CodecProfile};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction { Decode, Encode }
impl Direction { fn op(self) -> Operation { match self { Self::Decode => Operation::Decode, Self::Encode => Operation::Encode } } }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackendPolicy { Exact(Provider), Any }

/// The supplied StreamDesc identifies the compressed stream (output on encode).
/// Hardware/external matching is never enabled implicitly: a policy is mandatory.
pub struct OpenConfig {
    stream: StreamDesc, direction: Direction, policy: BackendPolicy, threads: u16, options:Option<ResolvedOptions>,
}
fn located(error:MediaError,s:&StreamDesc,stage:&'static str)->MediaError{
    error.with_context(crate::error::ErrorContext {stage:Some(stage),stream:Some(s.id()),epoch:Some(s.epoch()),..Default::default()})
}
impl OpenConfig {
    pub fn new(stream: StreamDesc, direction: Direction, policy: BackendPolicy, threads: u16) -> Result<Self> {
        if !(1..=256).contains(&threads) { return Err(MediaError::new(ErrorKind::InvalidData,"codec threads must be 1..=256")); }
        Ok(Self {stream,direction,policy,threads,options:None})
    }
    pub fn stream(&self) -> &StreamDesc { &self.stream }
    pub fn direction(&self) -> Direction { self.direction }
    pub fn policy(&self) -> BackendPolicy { self.policy }
    pub fn threads(&self) -> u16 { self.threads }
    pub fn with_options(mut self,x:ResolvedOptions)->Self{self.options=Some(x);self}
    pub fn options(&self)->Option<&ResolvedOptions>{self.options.as_ref()}
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Support { Supported, Unsupported }
/// Probe is read-only and must evaluate the whole configuration. Unsupported is
/// a normal discovery result. Other errors abort selection, never falling back.
pub trait DecodeFactory: Send + Sync {
    fn option_schema(&self)->Option<&Schema>{None}
    fn probe(&self, cfg: &OpenConfig) -> Result<Support>;
    fn open(&self, cfg: &OpenConfig) -> Result<Box<DecodeBackend>>;
}
pub trait EncodeFactory: Send + Sync {
    fn option_schema(&self)->Option<&Schema>{None}
    fn probe(&self, cfg: &OpenConfig) -> Result<Support>;
    fn open(&self, cfg: &OpenConfig) -> Result<Box<EncodeBackend>>;
}
pub enum Factory { Decode(Box<dyn DecodeFactory>), Encode(Box<dyn EncodeFactory>) }
impl Factory {
    fn option_schema(&self)->Option<&Schema>{match self{Self::Decode(f)=>f.option_schema(),Self::Encode(f)=>f.option_schema()}}
    fn op(&self) -> Operation { match self { Self::Decode(_) => Operation::Decode, Self::Encode(_) => Operation::Encode } }
    fn probe(&self, c: &OpenConfig) -> Result<Support> { match self { Self::Decode(f) => f.probe(c), Self::Encode(f) => f.probe(c) } }
}
/// Result for one matching descriptor at query time; only the last two values
/// mean a factory's runtime probe was actually called. None is qualification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProbeStatus {
    Planned, Unavailable, DeclaredWithoutFactory, ProfileMismatch, OptionsMismatch,
    RuntimeRejected, RuntimeSupported,
}
#[derive(Clone, Copy, Debug)]
pub struct ProbeRow<'a> { pub capability: &'a Capability, pub status: ProbeStatus }
/// Rows are in priority/ID order. A hard error is terminal: its descriptor
/// follows the last row, and no later descriptor has been probed.
#[must_use]
#[derive(Debug)]
pub struct ProbeReport<'a> {
    pub rows: Vec<ProbeRow<'a>>,
    pub failure: Option<(&'a Capability, MediaError)>,
}
enum Candidate<'a> { Skip(ProbeStatus), Supported(&'a Factory) }
pub enum Instance { Decode(GuardedDecoder), Encode(GuardedEncoder) }
pub struct Opened<'a> { pub capability: &'a Capability, pub instance: Instance }
/// Bound to the exact config probed; private fields prevent constructing a ticket.
pub struct Selected<'a,'q> { capability: &'a Capability, factory: &'a Factory, cfg: &'q OpenConfig }
impl<'a,'q> Selected<'a,'q> {
    pub fn capability(&self) -> &'a Capability { self.capability }
    /// A failed open propagates the original error. The factory must use RAII for
    /// partially constructed state; no alternative provider is attempted here.
    pub fn open(self) -> Result<Opened<'a>> {
        let s=self.cfg.stream();
        let instance=match self.factory {
            Factory::Decode(f)=>Instance::Decode(GuardedDecoder::for_media(s.id(),s.epoch(),s.kind(),f.open(self.cfg).map_err(|e|located(e,s,"codec.open"))?)),
            Factory::Encode(f)=>Instance::Encode(GuardedEncoder::for_media(s.id(),s.epoch(),s.kind(),f.open(self.cfg).map_err(|e|located(e,s,"codec.open"))?)),
        };
        Ok(Opened{capability:self.capability,instance})
    }
}
#[derive(Default)]
pub struct CatalogBuilder { meta: RegistryBuilder, factories: Vec<(String,Factory,Option<Schema>,Option<CodecProfile>)> }
impl CatalogBuilder {
    pub fn new() -> Self { Self::default() }
    /// Metadata-only entry. Even a declared-available descriptor registered
    /// here cannot execute; reports distinguish that from an observed result.
    pub fn register_declaration(&mut self, cap: Capability) -> Result<()> {
        self.meta.register(cap)
    }
    /// Register the descriptor and callable factory as one operation. Preflight
    /// allocations before RegistryBuilder::register, the only other fallible step.
    pub fn register(&mut self, cap: Capability, factory: Factory) -> Result<()> {
        self.register_with_profile(cap,factory,None)
    }
    /// Snapshot the profile in the immutable catalog. Absence means not declared.
    pub fn register_with_profile(&mut self,cap:Capability,factory:Factory,profile:Option<CodecProfile>)->Result<()> {
        if profile.as_ref().is_some_and(|p|p.kind()!=cap.media()) {
            return Err(MediaError::new(ErrorKind::InvalidData,"profile media mismatch"));
        }
        if cap.availability()!=Availability::DeclaredAvailable || cap.operation()!=factory.op() {
            return Err(MediaError::new(ErrorKind::InvalidData,"inactive capability or factory direction mismatch"));
        }
        let schema=factory.option_schema().copied();
        if schema.is_some_and(|s|s.owner()!=cap.id()){
            return Err(MediaError::new(ErrorKind::InvalidData,"factory option schema owner mismatch"));
        }
        if self.factories.len()>=4096 { return Err(MediaError::new(ErrorKind::ResourceLimit,"factory limit")); }
        let alloc=|| MediaError::new(ErrorKind::ResourceLimit,"factory catalog allocation");
        let mut id=String::new(); id.try_reserve_exact(cap.id().len()).map_err(|_|alloc())?; id.push_str(cap.id());
        self.factories.try_reserve(1).map_err(|_|alloc())?;
        self.meta.register(cap)?;
        self.factories.push((id,factory,schema,profile)); Ok(())
    }
    pub fn freeze(mut self) -> Catalog {
        self.factories.sort_unstable_by(|a,b| a.0.cmp(&b.0));
        Catalog{meta:self.meta.freeze(),factories:self.factories}
    }
}
pub struct Catalog { meta: Registry, factories: Vec<(String,Factory,Option<Schema>,Option<CodecProfile>)> }
impl Catalog {
    /// Static discovery only, in existing Registry order: priority DESC, ID ASC.
    pub fn descriptors(&self) -> &[Capability] { self.meta.list() }
    pub fn option_schema(&self,id:&str)->Result<Option<&Schema>>{
        match self.factories.binary_search_by(|(k,_,_,_)|k.as_str().cmp(id)) {
            Ok(i)=>Ok(self.factories[i].2.as_ref()),
            Err(_) if self.descriptors().iter().any(|c|c.id()==id)=>Ok(None),
            Err(_)=>Err(MediaError::new(ErrorKind::Unsupported,"unknown provider id")),
        }
    }
    pub fn capability_profile(&self,id:&str)->Result<Option<&CodecProfile>> {
        match self.factories.binary_search_by(|(k,_,_,_)|k.as_str().cmp(id)) {
            Ok(i)=>Ok(self.factories[i].3.as_ref()),
            Err(_) if self.descriptors().iter().any(|c|c.id()==id)=>Ok(None),
            Err(_)=>Err(MediaError::new(ErrorKind::Unsupported,"unknown provider id")),
        }
    }
    fn matches(cap: &Capability, cfg: &OpenConfig) -> bool {
        let s=cfg.stream();
        cap.operation()==cfg.direction().op() && cap.media()==s.kind()
            && !matches!(cfg.policy(),BackendPolicy::Exact(p) if p!=cap.provider())
            && (cap.name()==s.codec_name() || cap.aliases().iter().any(|a|a.as_str()==s.codec_name()))
    }
    fn assess_candidate(&self,cap:&Capability,cfg:&OpenConfig)->Result<Candidate<'_>> {
        use ProbeStatus::*;
        match cap.availability() {
            Availability::Planned=>return Ok(Candidate::Skip(Planned)),
            Availability::Unavailable=>return Ok(Candidate::Skip(Unavailable)),
            Availability::DeclaredAvailable=>(),
        }
        let Ok(idx)=self.factories.binary_search_by(|(id,_,_,_)|id.as_str().cmp(cap.id())) else {
            return Ok(Candidate::Skip(DeclaredWithoutFactory));
        };
        let (_,factory,schema,profile)=&self.factories[idx];
        let s=cfg.stream();
        if let Some(p)=profile {
            // Incomplete knowledge is not a rejection. Matching declarations
            // never substitute for the factory's runtime probe.
            if p.assess(s.kind(),s.params()).map_err(|e|located(e,s,"codec.profile"))?==Assessment::Contradicted {
                return Ok(Candidate::Skip(ProfileMismatch));
            }
        }
        match (schema.as_ref(),cfg.options()) {
            (None,None)=>(),
            (Some(schema),Some(opts)) if opts.is_for(schema)=>(),
            _=>return Ok(Candidate::Skip(OptionsMismatch)),
        }
        match factory.probe(cfg).map_err(|e|located(e,s,"codec.probe"))? {
            Support::Supported=>Ok(Candidate::Supported(factory)),
            Support::Unsupported=>Ok(Candidate::Skip(RuntimeRejected)),
        }
    }
    /// Explicit dynamic discovery. Unlike descriptors(), this queries all matching
    /// callable factories (subject to policy, declarations and schema), until a
    /// hard error. Does not open, select, cache, certify or substitute a provider.
    /// Preflight at most the registry's 4096 rows before the first probe.
    pub fn probe_report(&self,cfg:&OpenConfig)->Result<ProbeReport<'_>> {
        let matches=||self.descriptors().iter().filter(|cap|Self::matches(cap,cfg));
        let mut rows=Vec::new();
        rows.try_reserve_exact(matches().count()).map_err(|_|
            located(MediaError::new(ErrorKind::ResourceLimit,"probe report allocation"),cfg.stream(),"codec.report"))?;
        for capability in matches() {
            let status=match self.assess_candidate(capability,cfg) {
                Ok(Candidate::Supported(_))=>ProbeStatus::RuntimeSupported,
                Ok(Candidate::Skip(status))=>status,
                Err(err)=>return Ok(ProbeReport{rows,failure:Some((capability,err))}),
            };
            rows.push(ProbeRow{capability,status});
        }
        Ok(ProbeReport{rows,failure:None})
    }
    /// Probe eligible candidates in order, stopping at the first Supported.
    /// A hard error aborts; no provider is opened here.
    pub fn select<'a,'q>(&'a self, cfg: &'q OpenConfig) -> Result<Selected<'a,'q>> {
        for cap in self.descriptors().iter().filter(|cap|Self::matches(cap,cfg)) {
            if let Candidate::Supported(factory)=self.assess_candidate(cap,cfg)? {
                return Ok(Selected{capability:cap,factory,cfg});
            }
        }
        Err(located(MediaError::new(ErrorKind::Unsupported,"no factory supports this configuration"),cfg.stream(),"codec.select"))
    }
    /// Two-phase replacement: build locally first, then swap. On probe/open error
    /// the old session remains untouched. Not a drain or a hardware rollback API.
    pub fn replace<'a>(&'a self,cfg:&OpenConfig,active:&mut Option<Opened<'a>>) -> Result<()> {
        let next=self.select(cfg)?.open()?; *active=Some(next); Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Epoch,Frame,Packet,StreamId,codec::{PullOutcome,SubmitStatus},registry::MediaKind};
    use std::sync::{Arc,atomic::{AtomicUsize,Ordering}};
    struct Dummy;
    fn no_codec()->MediaError { MediaError::new(ErrorKind::Unsupported,"fixture has no codec") }
    impl crate::session::CodecBackend<Packet,Frame> for Dummy {
        fn submit(&mut self,_:&Packet)->Result<SubmitStatus>{Err(no_codec())}
        fn receive(&mut self)->Result<PullOutcome<Frame>>{Err(no_codec())}
        fn finish(&mut self)->Result<()>{Err(no_codec())}
        fn discard(&mut self,_:Epoch)->Result<()>{Err(no_codec())}
    }
    struct Probe { max:u16, opens:Arc<AtomicUsize>, open_fails:bool, probe_fails:bool }
    impl DecodeFactory for Probe {
        fn probe(&self,c:&OpenConfig)->Result<Support>{
            if self.probe_fails {return Err(MediaError::new(ErrorKind::Io,"probe failed"));}
            Ok(if c.threads()<=self.max {Support::Supported} else {Support::Unsupported})
        }
        fn open(&self,_:&OpenConfig)->Result<Box<DecodeBackend>>{
            self.opens.fetch_add(1,Ordering::SeqCst);
            if self.open_fails {Err(MediaError::new(ErrorKind::Io,"open failed"))} else {Ok(Box::new(Dummy))}
        }
    }
    fn fac(max:u16,open_fails:bool,probe_fails:bool)->(Factory,Arc<AtomicUsize>){
        let count=Arc::new(AtomicUsize::new(0));(Factory::Decode(Box::new(Probe{max,opens:count.clone(),open_fails,probe_fails})),count)
    }
    fn cap(id:&str,p:Provider,priority:i32,op:Operation,a:Availability)->Capability{
        Capability::new(id.into(),"demo".into(),vec!["alias".into()],MediaKind::Audio,op,p,"fixture".into(),priority,a).unwrap()
    }
    fn entry(id:&str,p:Provider,priority:i32)->Capability{cap(id,p,priority,Operation::Decode,Availability::DeclaredAvailable)}
    fn cfg(n:u16,policy:BackendPolicy)->Result<OpenConfig>{
        OpenConfig::new(StreamDesc::new(StreamId(1),Epoch(0),MediaKind::Audio,"alias",Default::default())?,Direction::Decode,policy,n)
    }
    #[test]fn declared_contradiction_skips_probe_but_unknown_and_match_still_probe(){
        use crate::caps::{Alternative,AudioRule,Numbers};
        use crate::params::{CodecParams,AudioParams,MediaParams};
        use crate::stream::StreamOptions;
        let p=CodecProfile::new(MediaKind::Audio,&[Alternative::Audio(AudioRule{rates_hz:Some(Numbers::OneOf(&[48000])),..Default::default()})]).unwrap();
        let mut b=CatalogBuilder::new();
        // This fixture fails every probe. Io means probe actually ran.
        b.register_with_profile(entry("fixture",Provider::NativeRust,1),fac(8,false,true).0,Some(p)).unwrap();
        let cat=b.freeze(); assert!(cat.capability_profile("fixture").unwrap().is_some());
        for (rate,err) in [(Some(44100),ErrorKind::Unsupported),(None,ErrorKind::Io),(Some(48000),ErrorKind::Io)]{
            let params=CodecParams{media:MediaParams::Audio(AudioParams{sample_rate_hz:rate,..Default::default()}),coding:Default::default()};
            let stream=StreamDesc::new(StreamId(1),Epoch(0),MediaKind::Audio,"alias",StreamOptions{params:Some(params),..Default::default()}).unwrap();
            let c=OpenConfig::new(stream,Direction::Decode,BackendPolicy::Any,1).unwrap();
            assert_eq!(cat.select(&c).err().unwrap().kind,err);
            let report=cat.probe_report(&c).unwrap();
            if rate==Some(44100) {
                assert!(report.failure.is_none());
                assert_eq!(report.rows[0].status,ProbeStatus::ProfileMismatch);
            } else {
                assert!(report.rows.is_empty());assert_eq!(report.failure.unwrap().1.kind,ErrorKind::Io);
            }
        }
    }
    #[test]fn tie_break_config_and_alias(){
        let mut b=CatalogBuilder::new(); let (z,zc)=fac(8,false,false); let (a,ac)=fac(1,false,false);
        b.register(entry("z",Provider::Os,5),z).unwrap();b.register(entry("a",Provider::NativeRust,5),a).unwrap();let cat=b.freeze();
        let c=cfg(1,BackendPolicy::Any).unwrap(); let t=cat.select(&c).unwrap(); assert_eq!(t.capability().id(),"a");
        assert_eq!(ac.load(Ordering::SeqCst),0);let _live=t.open().unwrap();assert_eq!(ac.load(Ordering::SeqCst),1);
        let c=cfg(2,BackendPolicy::Any).unwrap();assert_eq!(cat.select(&c).unwrap().capability().id(),"z");assert_eq!(zc.load(Ordering::SeqCst),0);
        let c=cfg(2,BackendPolicy::Exact(Provider::NativeRust)).unwrap();assert_eq!(cat.select(&c).err().unwrap().kind,ErrorKind::Unsupported);
        assert!(cfg(0,BackendPolicy::Any).is_err());assert!(cfg(257,BackendPolicy::Any).is_err());
    }
    #[test]fn catalog_registration_atomic(){
        let mut b=CatalogBuilder::new();
        for (op,a) in [(Operation::Encode,Availability::DeclaredAvailable),(Operation::Decode,Availability::Planned)] {
            assert!(b.register(cap("x",Provider::NativeRust,1,op,a),fac(1,false,false).0).is_err());
        }
        b.register(entry("x",Provider::NativeRust,1),fac(1,false,false).0).unwrap();assert!(b.register(entry("x",Provider::Os,1),fac(1,false,false).0).is_err());
        assert_eq!(b.freeze().descriptors().len(),1);
    }
    #[test]fn failed_replacement_keeps_old_and_never_opens_fallback(){
        let mut b=CatalogBuilder::new();let (first,first_calls)=fac(1,true,false);let (good,good_calls)=fac(8,false,false);
        b.register(entry("winner",Provider::NativeRust,10),first).unwrap();b.register(entry("other",Provider::Os,1),good).unwrap();let cat=b.freeze();
        let mut active=None;cat.replace(&cfg(2,BackendPolicy::Any).unwrap(),&mut active).unwrap();
        assert_eq!(cat.replace(&cfg(1,BackendPolicy::Any).unwrap(),&mut active).unwrap_err().kind,ErrorKind::Io);
        assert_eq!(active.as_ref().unwrap().capability.id(),"other");assert_eq!(first_calls.load(Ordering::SeqCst),1);assert_eq!(good_calls.load(Ordering::SeqCst),1);
    }
    #[test]fn hard_probe_failure_is_not_an_unsupported_probe(){
        let mut b=CatalogBuilder::new();let (broken,bc)=fac(8,false,true);let (other,oc)=fac(8,false,false);
        b.register(entry("bad",Provider::NativeRust,10),broken).unwrap();b.register(entry("other",Provider::Os,1),other).unwrap();let cat=b.freeze();
        assert_eq!(cat.select(&cfg(1,BackendPolicy::Any).unwrap()).err().unwrap().kind,ErrorKind::Io);
        assert_eq!(bc.load(Ordering::SeqCst)+oc.load(Ordering::SeqCst),0);
    }
    #[test]fn options_are_bound_to_registered_schema_before_probe(){
        use crate::options::{Domain,Presence,Spec,Value};
        struct Configured{schema:Schema,probes:Arc<AtomicUsize>}
        impl DecodeFactory for Configured{
            fn option_schema(&self)->Option<&Schema>{Some(&self.schema)}
            fn probe(&self,c:&OpenConfig)->Result<Support>{
                self.probes.fetch_add(1,Ordering::SeqCst);
                assert_eq!(c.options().unwrap().get("quality").unwrap().value,Value::Int(3));
                Ok(Support::Supported)
            }
            fn open(&self,_:&OpenConfig)->Result<Box<DecodeBackend>>{Ok(Box::new(Dummy))}
        }
        const SPECS:&[Spec]=&[Spec{key:"quality",domain:Domain::Int{min:1,max:4},presence:Presence::Default(Value::Int(3))}];
        let schema=Schema::new("x",1,SPECS).unwrap();let probes=Arc::new(AtomicUsize::new(0));
        let mut b=CatalogBuilder::new();
        assert!(b.register(entry("wrong",Provider::NativeRust,1),Factory::Decode(Box::new(Configured{schema,probes:probes.clone()}))).is_err());
        b.register(entry("x",Provider::NativeRust,1),Factory::Decode(Box::new(Configured{schema,probes:probes.clone()}))).unwrap();
        let cat=b.freeze();let c=cfg(1,BackendPolicy::Any).unwrap();
        assert!(cat.select(&c).is_err());
        let c=c.with_options(Schema::new("x",2,SPECS).unwrap().resolve(&[]).unwrap());
        assert!(cat.select(&c).is_err());assert_eq!(probes.load(Ordering::SeqCst),0);
        assert_eq!(cat.probe_report(&c).unwrap().rows[0].status,ProbeStatus::OptionsMismatch);
        assert_eq!(probes.load(Ordering::SeqCst),0);
        let c=cfg(1,BackendPolicy::Any).unwrap().with_options(cat.option_schema("x").unwrap().unwrap().resolve(&[]).unwrap());
        assert!(cat.select(&c).unwrap().open().is_ok());assert_eq!(probes.load(Ordering::SeqCst),1);
    }

    #[test]fn catalog_open_returns_guarded_session_not_raw_backend(){
        use crate::{MemoryBudget,SharedBytes};
        use crate::codec::{Decoder,CodecState};
        let mut b=CatalogBuilder::new();
        b.register(entry("x",Provider::NativeRust,1),fac(8,false,false).0).unwrap();
        let cat=b.freeze();let c=cfg(1,BackendPolicy::Any).unwrap();
        let Instance::Decode(mut session)=cat.select(&c).unwrap().open().unwrap().instance else {panic!("wrong direction")};
        let data=SharedBytes::copy_from_slice(&MemoryBudget::new(1),b"x").unwrap();
        let p=Packet::new(c.stream().id(),c.stream().epoch(),data,Default::default(),Default::default()).unwrap();
        let ptr=p.payload().as_slice().as_ptr();
        let e=session.push(p).unwrap_err();
        assert_eq!(e.error.kind,ErrorKind::Unsupported);assert_eq!(session.state(),CodecState::Failed);
        assert_eq!(e.input.payload().as_slice().as_ptr(),ptr);
        assert_eq!(session.push(e.input).unwrap_err().error.kind,ErrorKind::InvalidState);
    }


    #[test]
    fn hard_probe_and_open_errors_include_exact_stage_and_stream() {
        for (probe,open,stage) in [(true,false,"codec.probe"),(false,true,"codec.open")] {
            let mut b=CatalogBuilder::new();b.register(entry("x",Provider::NativeRust,1),fac(8,open,probe).0).unwrap();
            let cat=b.freeze();let c=cfg(1,BackendPolicy::Any).unwrap();
            let err=cat.select(&c).and_then(|s|s.open()).err().unwrap();
            assert_eq!(err.kind,ErrorKind::Io);assert_eq!(err.context().stage,Some(stage));
            assert_eq!(err.context().epoch,Some(Epoch(0)));assert_eq!(err.context().stream,Some(StreamId(1)));
        }
    }

    #[test]
    fn report_separates_declarations_from_runtime_without_opening() {
        use ProbeStatus::*;
        let mut b=CatalogBuilder::new();
        for (id,a) in [("a",Availability::Planned),("b",Availability::Unavailable),("c",Availability::DeclaredAvailable)] {
            b.register_declaration(cap(id,Provider::Os,1,Operation::Decode,a)).unwrap();
        }
        let (yes,y)=fac(8,false,false);let (no,n)=fac(1,false,false);
        b.register(entry("e",Provider::Os,1),yes).unwrap();b.register(entry("d",Provider::Os,1),no).unwrap();
        b.register(entry("ignored",Provider::NativeRust,8),fac(8,false,true).0).unwrap();
        // Metadata and dynamic rows distinct; alias and explicit provider matter.
        let cat=b.freeze();let c=cfg(2,BackendPolicy::Exact(Provider::Os)).unwrap();
        assert_eq!(cat.descriptors().len(),6);
        for id in ["a","b","c"] {
            assert!(cat.option_schema(id).unwrap().is_none());
            assert!(cat.capability_profile(id).unwrap().is_none());
        }
        assert_eq!(cat.option_schema("unknown").unwrap_err().kind,ErrorKind::Unsupported);
        assert_eq!(cat.capability_profile("unknown").unwrap_err().kind,ErrorKind::Unsupported);
        let report=cat.probe_report(&c).unwrap();
        assert!(report.failure.is_none());
        assert_eq!(report.rows.iter().map(|r|(r.capability.id(),r.status)).collect::<Vec<_>>(),
            vec![("a",Planned),("b",Unavailable),("c",DeclaredWithoutFactory),("d",RuntimeRejected),("e",RuntimeSupported)]);
        assert_eq!(cat.select(&c).unwrap().capability().id(),"e");
        assert_eq!(y.load(Ordering::SeqCst)+n.load(Ordering::SeqCst),0);
    }
    #[test]
    fn dynamic_listing_continues_after_support_but_not_after_a_hard_failure() {
        struct Count(Arc<AtomicUsize>);
        impl DecodeFactory for Count {
            fn probe(&self,_:&OpenConfig)->Result<Support>{
                self.0.fetch_add(1,Ordering::SeqCst);Ok(Support::Supported)
            }
            fn open(&self,_:&OpenConfig)->Result<Box<DecodeBackend>>{panic!("report opened a provider")}
        }
        let calls=Arc::new(AtomicUsize::new(0));
        let mut b=CatalogBuilder::new();
        b.register(entry("first",Provider::Os,3),Factory::Decode(Box::new(Count(calls.clone())))).unwrap();
        b.register(entry("failed",Provider::Os,2),fac(8,false,true).0).unwrap();
        b.register(entry("later",Provider::Os,1),Factory::Decode(Box::new(Count(calls.clone())))).unwrap();
        let cat=b.freeze();
        assert_eq!(cat.descriptors().len(),3);assert_eq!(calls.load(Ordering::SeqCst),0);
        let report=cat.probe_report(&cfg(1,BackendPolicy::Any).unwrap()).unwrap();
        assert_eq!(report.rows.len(),1);assert_eq!(report.rows[0].status,ProbeStatus::RuntimeSupported);
        let (cap,err)=report.failure.unwrap();assert_eq!(cap.id(),"failed");
        assert_eq!(err.kind,ErrorKind::Io);assert_eq!(err.context().stage,Some("codec.probe"));
        assert_eq!(calls.load(Ordering::SeqCst),1);
    }
}
