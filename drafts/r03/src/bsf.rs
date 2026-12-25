//! Narrow executable BSF registry; separate from encoder/decoder factories.
//! AAC-LC ADTS to ASC only, one complete packet and fixed configuration per
//! epoch. No AAC decode, silent config change, concatenated frames or fallback.
use crate::adts;
use fm_core::{Epoch, ErrorKind, MediaError, Packet, Result, StreamId};
use fm_core::registry::{Availability,Capability,MediaKind,Operation,Provider,Registry,RegistryBuilder};

pub struct BsfCatalog { registry:Registry }
impl BsfCatalog {
    pub fn new()->Result<Self>{
        let mut b=RegistryBuilder::new();
        b.register(Capability::new("native.aac_adtstoasc".into(),"aac_adtstoasc".into(),vec![],
            MediaKind::Audio,Operation::BitstreamFilter,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?)?;
        b.register(Capability::new("native.h264_mp4toannexb".into(),"h264_mp4toannexb".into(),vec![],
            MediaKind::Video,Operation::BitstreamFilter,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?)?;
        b.register(Capability::new("native.hevc_mp4toannexb".into(),"hevc_mp4toannexb".into(),vec![],
            MediaKind::Video,Operation::BitstreamFilter,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?)?;
        b.register(Capability::new("native.dump_extra".into(),"dump_extra".into(),vec![],
            MediaKind::Video,Operation::BitstreamFilter,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?)?;
        b.register(Capability::new("native.vp9_superframe_split".into(),"vp9_superframe_split".into(),vec![],
            MediaKind::Video,Operation::BitstreamFilter,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?)?;
        b.register(Capability::new("native.extract_extradata".into(),"extract_extradata".into(),vec![],
            MediaKind::Video,Operation::BitstreamFilter,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?)?;
        for (name,media) in [("trace_headers",MediaKind::Video),("showinfo",MediaKind::Data),("null",MediaKind::Data),("vp9_raw_reorder",MediaKind::Video),("dts2pts",MediaKind::Video),("truehd_core",MediaKind::Audio),("h264_redundant_pps",MediaKind::Video),("dovi_split",MediaKind::Video),("side_data",MediaKind::Data),("noise",MediaKind::Data),("dv_error_marker",MediaKind::Video),("hapqa_extract",MediaKind::Video),("eia608_to_smpte436m",MediaKind::Subtitle),("smpte436m_to_eia608",MediaKind::Data),("dca_core",MediaKind::Audio),("eac3_core",MediaKind::Audio),("chomp",MediaKind::Data),("remove_extra",MediaKind::Video),("av1_metadata",MediaKind::Video),("h264_metadata",MediaKind::Video),("hevc_metadata",MediaKind::Video),("filter_units",MediaKind::Video),("mov2textsub",MediaKind::Subtitle),("text2movsub",MediaKind::Subtitle),("mpeg2_metadata",MediaKind::Video),("pcm_rechunk",MediaKind::Audio),("opus_metadata",MediaKind::Audio),("vp9_metadata",MediaKind::Video),("vp9_superframe",MediaKind::Video),("mpeg4_unpack_bframes",MediaKind::Video),("prores_metadata",MediaKind::Video),("jpegapp",MediaKind::Video),("mjpeg2jpeg",MediaKind::Video),("mjpegadump",MediaKind::Video),("av1_frame_merge",MediaKind::Video),("av1_frame_split",MediaKind::Video),("imxdump",MediaKind::Video),("pgs_frame_merge",MediaKind::Subtitle)] {
            b.register(Capability::new(format!("native.{name}"),name.into(),vec![],
                media,Operation::BitstreamFilter,Provider::NativeRust,
                env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?)?;
        }
        b.register(Capability::new("native.vvc_metadata".into(),"vvc_metadata".into(),vec![],
            MediaKind::Video,Operation::BitstreamFilter,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?)?;
        b.register(Capability::new("native.vvc_mp4toannexb".into(),"vvc_mp4toannexb".into(),vec![],
            MediaKind::Video,Operation::BitstreamFilter,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?)?;
        b.register(Capability::new("native.setts".into(),"setts".into(),vec![],
            MediaKind::Video,Operation::BitstreamFilter,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?)?;
        b.register(Capability::new("native.trim".into(),"trim".into(),vec![],
            MediaKind::Video,Operation::BitstreamFilter,Provider::NativeRust,
            env!("CARGO_PKG_VERSION").into(),0,Availability::DeclaredAvailable)?)?;
        Ok(Self{registry:b.freeze()})
    }
    pub fn open_vvc_aud(&self,name:&str,mode:crate::vvc_aud53::Mode,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::vvc_aud53::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.vvc_metadata"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong VVC AUD profile"));}
        Ok(crate::vvc_aud53::Filter::new(mode,budget,stream,epoch))
    }
    pub fn open_vvc_mp4(&self,name:&str,vvcc:&[u8],budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::vvc_mp4toannexb54::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.vvc_mp4toannexb"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong VVC Annex B profile"));}
        crate::vvc_mp4toannexb54::Filter::new(vvcc,budget,stream,epoch)
    }
    pub fn open_setts(&self,name:&str,scale:i64,offset:i64,clock:fm_core::TimeBase,stream:StreamId,epoch:Epoch)->Result<crate::setts55::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.setts"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong setts profile"));}
        crate::setts55::Filter::new(scale,offset,clock,stream,epoch)
    }
    pub fn open_trace_av1_88(&self,name:&str,s:StreamId,e:Epoch)->Result<crate::trace_av1_88::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.trace_headers"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong AV1 trace header profile"))}
        Ok(crate::trace_av1_88::Filter::new(s,e))
    }
    pub fn open_trace_hevc87(&self,name:&str,s:StreamId,e:Epoch)->Result<crate::trace_hevc87::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.trace_headers"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong HEVC trace header profile"))}
        Ok(crate::trace_hevc87::Filter::new(s,e))
    }
    pub fn open_trace_avc86(&self,name:&str,s:StreamId,e:Epoch)->Result<crate::trace_avc86::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.trace_headers"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong AVC trace header profile"))}
        Ok(crate::trace_avc86::Filter::new(s,e))
    }
    pub fn open_trace85(&self,name:&str,s:StreamId,e:Epoch)->Result<crate::trace_headers85::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.trace_headers"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong trace header profile"))}
        Ok(crate::trace_headers85::Filter::new(s,e))
    }
    pub fn open_diagnostic83(&self,name:&str,s:StreamId,e:Epoch)->Result<crate::showinfo83::Filter>{
        let d=self.registry.select(name,MediaKind::Data,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        let mode=match d.id(){"native.showinfo"=>crate::showinfo83::Mode::ShowInfo,"native.null"=>crate::showinfo83::Mode::Null,_=>return Err(MediaError::new(ErrorKind::Unsupported,"wrong diagnostic BSF"))};
        Ok(crate::showinfo83::Filter::new(mode,s,e))
    }
    pub fn open_vp9_raw82(&self,name:&str,budget:fm_core::MemoryBudget,s:StreamId,e:Epoch,clock:fm_core::TimeBase)->Result<crate::vp9_raw_reorder82::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.vp9_raw_reorder"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong VP9 raw reorder profile"))}
        Ok(crate::vp9_raw_reorder82::Filter::new(budget,s,e,clock))
    }
    pub fn open_dts2pts81(&self,name:&str,s:StreamId,e:Epoch,clock:fm_core::TimeBase,delay:u8)->Result<crate::dts2pts81::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.dts2pts"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong dts2pts profile"))}
        crate::dts2pts81::Filter::new(s,e,clock,delay)
    }
    pub fn open_truehd_core80(&self,name:&str,budget:fm_core::MemoryBudget,s:StreamId,e:Epoch)->Result<crate::truehd_core80::Filter>{
        let d=self.registry.select(name,MediaKind::Audio,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.truehd_core"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong TrueHD core profile"))}
        Ok(crate::truehd_core80::Filter::new(budget,s,e))
    }
    pub fn open_h264_pps76(&self,name:&str,budget:fm_core::MemoryBudget,s:StreamId,e:Epoch)->Result<crate::h264_pps76::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.h264_redundant_pps"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong AVC PPS profile"))}
        Ok(crate::h264_pps76::Filter::new(budget,s,e))
    }
    pub fn open_dovi_split75(&self,name:&str,mode:crate::dovi_split75::Mode,budget:fm_core::MemoryBudget,s:StreamId,e:Epoch)->Result<crate::dovi_split75::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.dovi_split"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong dovi split profile"))}
        Ok(crate::dovi_split75::Filter::new(mode,budget,s,e))
    }
    pub fn open_skip_samples73(&self,name:&str,s:StreamId,e:Epoch)->Result<crate::side_data73::Filter>{
        let d=self.registry.select(name,MediaKind::Data,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.side_data"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong side data BSF"))}
        Ok(crate::side_data73::Filter::new(s,e))
    }
    pub fn open_noise73(&self,name:&str,cfg:crate::noise73::Config,budget:fm_core::MemoryBudget,s:StreamId,e:Epoch)->Result<crate::noise73::Filter>{
        let d=self.registry.select(name,MediaKind::Data,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.noise"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong noise BSF"))}
        crate::noise73::Filter::new(cfg,budget,s,e)
    }
    pub fn open_dv_marker(&self,name:&str,mask:u16,budget:fm_core::MemoryBudget,s:StreamId,e:Epoch)->Result<crate::dv_marker68::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.dv_error_marker"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong DV error marker filter"))}
        crate::dv_marker68::Filter::new(mask,budget,s,e)
    }
    pub fn open_hapqa(&self,name:&str,tex:crate::hapqa67::Texture,w:u16,h:u16,budget:fm_core::MemoryBudget,s:StreamId,e:Epoch)->Result<crate::hapqa67::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.hapqa_extract"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong HAP texture filter"))}
        crate::hapqa67::Filter::new(tex,w,h,budget,s,e)
    }
    pub fn open_cc436m_encode(&self,name:&str,c:crate::cc436m65::Config,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::cc436m65::Filter>{
        let d=self.registry.select(name,MediaKind::Subtitle,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.eia608_to_smpte436m"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong EIA608 caption profile"));}
        crate::cc436m65::Filter::new(crate::cc436m65::Mode::Encode(c),budget,stream,epoch)
    }
    pub fn open_cc436m_decode(&self,name:&str,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::cc436m65::Filter>{
        let d=self.registry.select(name,MediaKind::Data,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.smpte436m_to_eia608"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong SMPTE436M caption profile"));}
        crate::cc436m65::Filter::new(crate::cc436m65::Mode::Decode,budget,stream,epoch)
    }
    pub fn open_dca_core(&self,name:&str,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::dca_core58::Filter>{
        let d=self.registry.select(name,MediaKind::Audio,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.dca_core"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong DTS core profile"));}
        Ok(crate::dca_core58::Filter::new(budget,stream,epoch))
    }
    pub fn open_eac3_core(&self,name:&str,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::eac3_core57::Filter>{
        let d=self.registry.select(name,MediaKind::Audio,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.eac3_core"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong E-AC-3 core profile"));}
        Ok(crate::eac3_core57::Filter::new(budget,stream,epoch))
    }
    pub fn open_trim(&self,name:&str,mode:crate::trim56::Mode,start:i64,end:i64,clock:fm_core::TimeBase,stream:StreamId,epoch:Epoch)->Result<crate::trim56::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.trim"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong trim profile"));}
        crate::trim56::Filter::new(mode,start,end,clock,stream,epoch)
    }
    pub fn descriptors(&self)->&[Capability]{self.registry.list()}
    pub fn open_opus_gain(&self,name:&str,head:&[u8],gain:i16,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::metadata_bsf29::OpusGain>{
        let d=self.registry.select(name,MediaKind::Audio,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.opus_metadata"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong Opus metadata profile"));}
        crate::metadata_bsf29::OpusGain::new(head,gain,budget,stream,epoch)
    }
    pub fn open_vp9_color(&self,name:&str,color:u8,full:bool,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::metadata_bsf29::Vp9Color>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.vp9_metadata"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong VP9 metadata profile"));}
        crate::metadata_bsf29::Vp9Color::new(color,full,budget,stream,epoch)
    }
    pub fn open_pcm_rechunk(&self,name:&str,channels:u16,rate:u32,samples:usize,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::pcm_rechunk28::Rechunk>{
        let d=self.registry.select(name,MediaKind::Audio,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.pcm_rechunk"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong PCM rechunk profile"));}
        crate::pcm_rechunk28::Rechunk::new(channels,rate,samples,budget,stream,epoch)
    }
    pub fn open_text_framing(&self,name:&str,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::text_bsf27::TextFilter>{
        let d=self.registry.select(name,MediaKind::Subtitle,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        let encode=match d.id(){"native.text2movsub"=>true,"native.mov2textsub"=>false,_=>return Err(MediaError::new(ErrorKind::Unsupported,"wrong subtitle framing profile"))};
        Ok(crate::text_bsf27::TextFilter::new(encode,budget,stream,epoch))
    }
    pub fn open_mpeg2_aspect(&self,name:&str,wide:bool,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::text_bsf27::AspectFilter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.mpeg2_metadata"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong MPEG2 aspect profile"));}
        Ok(crate::text_bsf27::AspectFilter::new(wide,budget,stream,epoch))
    }
    pub fn open_filter_units(&self,name:&str,codec:crate::aud_bsf26::Codec,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::aud_bsf26::SeiFilter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.filter_units"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong filter_units profile"));}
        Ok(crate::aud_bsf26::SeiFilter::new(codec,budget,stream,epoch))
    }
    pub fn open_aud(&self,name:&str,mode:crate::aud_bsf26::Mode,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::aud_bsf26::AudFilter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        let codec=match d.id(){"native.h264_metadata"=>crate::aud_bsf26::Codec::H264,"native.hevc_metadata"=>crate::aud_bsf26::Codec::Hevc,_=>return Err(MediaError::new(ErrorKind::Unsupported,"wrong AUD BSF profile"))};
        Ok(crate::aud_bsf26::AudFilter::new(codec,mode,budget,stream,epoch))
    }
    pub fn open_chomp(&self,name:&str,stream:StreamId,epoch:Epoch)->Result<crate::packet_bsf25::PacketFilter>{
        let d=self.registry.select(name,MediaKind::Data,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.chomp"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong chomp BSF profile"));}
        Ok(crate::packet_bsf25::PacketFilter::chomp(stream,epoch))
    }
    pub fn open_remove_extra(&self,name:&str,extra:&[u8],frequency:crate::mpeg2_extra::Frequency,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::packet_bsf25::PacketFilter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.remove_extra"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong remove_extra BSF profile"));}
        crate::packet_bsf25::PacketFilter::remove_extra(extra,frequency,budget,stream,epoch)
    }
    pub fn open_av1_td(&self,name:&str,mode:crate::av1_td25::Mode,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::av1_td25::TemporalDelimiter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.av1_metadata"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong AV1 TD BSF profile"));}
        Ok(crate::av1_td25::TemporalDelimiter::new(mode,budget,stream,epoch))
    }
    pub fn open_extract_extra(&self,name:&str,codec:crate::extract_extra25::Codec,mode:crate::extract_extra25::Mode,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::extract_extra25::ExtractExtra>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.extract_extradata"{return Err(MediaError::new(ErrorKind::Internal,"no executable extradata extractor for descriptor"));}
        Ok(crate::extract_extra25::ExtractExtra::new(codec,mode,budget,stream,epoch))
    }
    pub fn open_imxdump(&self,name:&str,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::imxdump47::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.imxdump"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong IMX profile"));}
        Ok(crate::imxdump47::Filter::new(budget,stream,epoch))
    }
    pub fn open_mjpegadump(&self,name:&str,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::mjpegadump37::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.mjpegadump"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong abbreviated AVI1 profile"));}
        Ok(crate::mjpegadump37::Filter::new(budget,stream,epoch))
    }
    pub fn open_mjpeg2jpeg(&self,name:&str,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::mjpeg2jpeg35::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.mjpeg2jpeg"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong abbreviated AVI1 profile"));}
        Ok(crate::mjpeg2jpeg35::Filter::new(budget,stream,epoch))
    }
    pub fn open_jpegapp(&self,name:&str,sidecar:&[u8],budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::jpegapp34::AppFilter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.jpegapp"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong JPEG APP profile"));}
        crate::jpegapp34::AppFilter::new(sidecar,budget,stream,epoch)
    }
    pub fn open_prores_metadata(&self,name:&str,primaries:u8,transfer:u8,matrix:u8,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::prores_bsf32::Metadata>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.prores_metadata"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong ProRes metadata profile"));}
        crate::prores_bsf32::Metadata::new(primaries,transfer,matrix,budget,stream,epoch)
    }
    pub fn open_mpeg4_unpack(&self,name:&str,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::mpeg4_unpack31::Unpack>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.mpeg4_unpack_bframes"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong MPEG4 packed B profile"));}
        Ok(crate::mpeg4_unpack31::Unpack::new(budget,stream,epoch))
    }
    pub fn open_av1_split(&self,name:&str,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::av1_split46::Filter>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.av1_frame_split"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong AV1 split profile"));}
        Ok(crate::av1_split46::Filter::new(budget,stream,epoch))
    }
    pub fn open_av1_merge(&self,name:&str,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::av1_merge45::Merge>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.av1_frame_merge"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong AV1 merge profile"));}
        Ok(crate::av1_merge45::Merge::new(budget,stream,epoch))
    }
    pub fn open_pgs_merge(&self,name:&str,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::pgs_merge48::Merge>{
        let d=self.registry.select(name,MediaKind::Subtitle,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.pgs_frame_merge"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong PGS merge profile"));}
        Ok(crate::pgs_merge48::Merge::new(budget,stream,epoch))
    }
    pub fn open_vp9_merge(&self,name:&str,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::vp9_merge30::Merge>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.vp9_superframe"{return Err(MediaError::new(ErrorKind::Unsupported,"wrong VP9 merge profile"));}
        Ok(crate::vp9_merge30::Merge::new(budget,stream,epoch))
    }
    pub fn open_vp9_split(&self,name:&str,stream:StreamId,epoch:Epoch)->Result<crate::vp9_superframe11::Split>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.vp9_superframe_split"{return Err(MediaError::new(ErrorKind::Internal,"no executable VP9 splitter for descriptor"));}
        Ok(crate::vp9_superframe11::Split::new(stream,epoch))
    }
    pub fn open_dump_extra(&self,name:&str,extra:&[u8],frequency:crate::mpeg2_extra::Frequency,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<crate::mpeg2_extra::DumpExtra>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.dump_extra"{return Err(MediaError::new(ErrorKind::Internal,"no executable dump_extra BSF for descriptor"));}
        crate::mpeg2_extra::DumpExtra::new(extra,frequency,budget,stream,epoch)
    }
    pub fn open_hevc(&self,name:&str,hvcc:&[u8],budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<HevcAnnexB>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.hevc_mp4toannexb"{return Err(MediaError::new(ErrorKind::Internal,"no executable HEVC BSF for descriptor"));}
        Ok(HevcAnnexB{config:crate::hevc::Hvcc::parse(hvcc)?,budget,stream,epoch,closed:false})
    }
    pub fn open_h264(&self,name:&str,avcc:&[u8],budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch)->Result<H264AnnexB>{
        let d=self.registry.select(name,MediaKind::Video,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.h264_mp4toannexb"{return Err(MediaError::new(ErrorKind::Internal,"no executable H264 BSF for descriptor"));}
        Ok(H264AnnexB{config:crate::h264::Avcc::parse(avcc)?,budget,stream,epoch,closed:false})
    }
    pub fn open(&self,name:&str,stream:StreamId,epoch:Epoch)->Result<AdtsToAsc>{
        let d=self.registry.select(name,MediaKind::Audio,Operation::BitstreamFilter,Some(Provider::NativeRust))?;
        if d.id()!="native.aac_adtstoasc" {return Err(MediaError::new(ErrorKind::Internal,"no executable BSF for descriptor"));}
        Ok(AdtsToAsc{stream,epoch,config:None,closed:false})
    }
}
/// Successful call returns the transformed packet; the decoder configuration
/// is emitted once at epoch start. Subsequent packets cannot silently change it.
#[derive(Debug)]
pub struct FilteredPacket { pub packet:Packet, pub new_config:Option<[u8;2]> }
pub struct AdtsToAsc { stream:StreamId,epoch:Epoch,config:Option<[u8;2]>,closed:bool }
impl AdtsToAsc {
    pub fn config(&self)->Option<[u8;2]>{self.config}
    pub fn transform(&mut self, input:&Packet)->Result<FilteredPacket>{
        if self.closed || input.stream()!=self.stream || input.epoch()!=self.epoch {
            return Err(MediaError::new(ErrorKind::InvalidState,"closed BSF or stale stream/epoch"));
        }
        let (asc,packet)=adts::strip_packet(input)?;
        if self.config.is_some_and(|c|c!=asc) {
            return Err(MediaError::new(ErrorKind::Unsupported,"ADTS config changed; reset epoch explicitly"));
        }
        let new_config=if self.config.is_none(){Some(asc)}else{None};
        self.config=Some(asc);
        Ok(FilteredPacket{packet,new_config})
    }
    pub fn finish(&mut self)->Result<()>{
        if self.closed{return Err(MediaError::new(ErrorKind::InvalidState,"BSF already finished"));}
        self.closed=true;Ok(())
    }
    pub fn reset(&mut self,new_epoch:Epoch)->Result<()>{
        if new_epoch.0<=self.epoch.0{return Err(MediaError::new(ErrorKind::InvalidState,"BSF reset requires newer epoch"));}
        self.epoch=new_epoch;self.closed=false;self.config=None;Ok(())
    }
}
/// One complete AVCC access unit at a time; no H.264 decoding. Fixed
/// validated parameter configuration; each converted IDR is self-contained.
pub struct H264AnnexB {
    config:crate::h264::Avcc,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,
}
impl H264AnnexB {
    pub fn transform(&mut self, input:&Packet)->Result<Packet>{
        if self.closed||input.stream()!=self.stream||input.epoch()!=self.epoch{
            return Err(MediaError::new(ErrorKind::InvalidState,"closed H264 BSF or stale stream/epoch"));
        }
        if input.flags().corrupt||input.flags().discard||!input.side_data().is_empty(){
            return Err(MediaError::new(ErrorKind::Unsupported,"H264 BSF refuses corrupt/discard or opaque side data"));
        }
        let bytes=self.config.to_annex_b(input.payload().as_slice())?;
        let mut annotations=fm_core::packet::PacketAnnotations::default();
        for entry in input.metadata(){annotations.push_tag(entry.clone())?;}
        let header=fm_core::packet::PacketHeader{pts:input.pts(),dts:input.dts(),duration:input.duration(),position:input.position(),flags:input.flags()};
        Packet::new(input.stream(),input.epoch(),fm_core::SharedBytes::copy_from_slice(&self.budget,&bytes)?,header,annotations)
    }
    pub fn finish(&mut self)->Result<()>{
        if self.closed{return Err(MediaError::new(ErrorKind::InvalidState,"H264 BSF already finished"));}
        self.closed=true;Ok(())
    }
    pub fn reset(&mut self,new_epoch:Epoch)->Result<()>{
        if new_epoch.0<=self.epoch.0{return Err(MediaError::new(ErrorKind::InvalidState,"H264 BSF reset requires newer epoch"));}
        self.epoch=new_epoch;self.closed=false;Ok(())
    }
}
/// One complete HEVC AU at a time; no codec decode. Config is fixed per epoch.
pub struct HevcAnnexB {
    config:crate::hevc::Hvcc,budget:fm_core::MemoryBudget,stream:StreamId,epoch:Epoch,closed:bool,
}
impl HevcAnnexB {
    pub fn transform(&mut self, input:&Packet)->Result<Packet>{
        if self.closed||input.stream()!=self.stream||input.epoch()!=self.epoch{
            return Err(MediaError::new(ErrorKind::InvalidState,"closed HEVC BSF or stale stream/epoch"));
        }
        if input.flags().corrupt||input.flags().discard||!input.side_data().is_empty(){
            return Err(MediaError::new(ErrorKind::Unsupported,"HEVC BSF refuses corrupt/discard or opaque side data"));
        }
        let bytes=self.config.to_annex_b(input.payload().as_slice())?;
        let mut annotations=fm_core::packet::PacketAnnotations::default();
        for entry in input.metadata(){annotations.push_tag(entry.clone())?;}
        let header=fm_core::packet::PacketHeader{pts:input.pts(),dts:input.dts(),duration:input.duration(),position:input.position(),flags:input.flags()};
        Packet::new(input.stream(),input.epoch(),fm_core::SharedBytes::copy_from_slice(&self.budget,&bytes)?,header,annotations)
    }
    pub fn finish(&mut self)->Result<()>{
        if self.closed{return Err(MediaError::new(ErrorKind::InvalidState,"HEVC BSF already finished"));}
        self.closed=true;Ok(())
    }
    pub fn reset(&mut self,new_epoch:Epoch)->Result<()>{
        if new_epoch.0<=self.epoch.0{return Err(MediaError::new(ErrorKind::InvalidState,"HEVC BSF reset requires newer epoch"));}
        self.epoch=new_epoch;self.closed=false;Ok(())
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use fm_core::{MemoryBudget,SharedBytes,TimeBase,Timestamp};
    use fm_core::packet::PacketHeader;
    fn packet(epoch:Epoch,index:u8)->Packet{
        let bytes=[0xff,0xf1,0x40|(index<<2),0x80,0x01,0x1f,0xfc,0x42];
        Packet::new(StreamId(1),epoch,SharedBytes::copy_from_slice(&MemoryBudget::new(8),&bytes).unwrap(),
            PacketHeader{pts:Some(Timestamp::new(-1,TimeBase::new(1,48000).unwrap())),..Default::default()},Default::default()).unwrap()
    }
    #[test]
    fn registered_exact_selection_configuration_epoch_and_zero_copy(){
        let c=BsfCatalog::new().unwrap();
        assert!(c.descriptors().iter().any(|d|d.id()=="native.extract_extradata"));
        assert_eq!(c.descriptors().len(),48);
        assert!(c.descriptors().iter().any(|d|d.id()=="native.trace_headers"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.showinfo"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.null"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.vp9_raw_reorder"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.dts2pts"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.truehd_core"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.h264_redundant_pps"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.dovi_split"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.side_data"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.noise"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.dv_error_marker"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.hapqa_extract"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.trim"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.eac3_core"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.dca_core"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.eia608_to_smpte436m"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.smpte436m_to_eia608"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.setts"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.vvc_mp4toannexb"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.vvc_metadata"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.pcm_rechunk"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.opus_metadata"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.vp9_metadata"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.vp9_superframe"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.mpeg4_unpack_bframes"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.prores_metadata"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.jpegapp"));
        assert!(c.descriptors().iter().any(|d|d.id()=="native.mjpeg2jpeg"));
        for id in ["native.text2movsub","native.mov2textsub","native.mpeg2_metadata"]{assert!(c.descriptors().iter().any(|d|d.id()==id));}
        for id in ["native.h264_metadata","native.hevc_metadata","native.filter_units"]{assert!(c.descriptors().iter().any(|d|d.id()==id));}
        assert!(c.open("unknown",StreamId(1),Epoch(0)).is_err());
        let mut f=c.open("aac_adtstoasc",StreamId(1),Epoch(0)).unwrap();
        let p=packet(Epoch(0),3);
        let q=f.transform(&p).unwrap();
        assert_eq!(q.new_config,Some([0x11,0x90]));
        assert_eq!(q.packet.payload().as_slice(),&[0x42]);
        assert_eq!(q.packet.payload().as_slice().as_ptr(),p.payload().as_slice()[7..].as_ptr());
        assert_eq!(q.packet.pts(),p.pts());
        assert!(f.transform(&p).unwrap().new_config.is_none());
        assert!(f.transform(&packet(Epoch(0),4)).is_err());
        assert_eq!(f.config(),Some([0x11,0x90]));
        f.finish().unwrap();
        assert!(f.transform(&p).is_err());
        assert!(f.reset(Epoch(0)).is_err());
        f.reset(Epoch(1)).unwrap();
        assert!(f.transform(&p).is_err());
        assert_eq!(f.transform(&packet(Epoch(1),4)).unwrap().new_config,Some([0x12,0x10]));
    }
    #[test]
    fn actual_h264_registry_filters_and_preserves_packet_clock(){
        let c=BsfCatalog::new().unwrap();
        let avcc=[1,0x42,0,0x1e,0xff,0xe1,0,5,0x67,0x42,0,0x1e,0x80,1,0,2,0x68,0xc0];
        let budget=MemoryBudget::new(1024);
        let mut f=c.open_h264("h264_mp4toannexb",&avcc,budget.clone(),StreamId(2),Epoch(0)).unwrap();
        let base=TimeBase::new(1,25).unwrap();
        let input=[0,0,0,2,0x65,0xb8];
        let header=PacketHeader{pts:Some(Timestamp::new(-1,base)),dts:Some(Timestamp::new(-2,base)),duration:Some(Timestamp::new(1,base)),position:Some(7),..Default::default()};
        let packet=Packet::new(StreamId(2),Epoch(0),SharedBytes::copy_from_slice(&budget,&input).unwrap(),header,Default::default()).unwrap();
        let out=f.transform(&packet).unwrap();
        assert_eq!(out.payload().as_slice(),&[0,0,0,1,0x67,0x42,0,0x1e,0x80,0,0,0,1,0x68,0xc0,0,0,0,1,0x65,0xb8]);
        assert_eq!((out.pts(),out.dts(),out.duration(),out.position()),(header.pts,header.dts,header.duration,header.position));
        assert_eq!(packet.payload().as_slice(),&input);
        f.finish().unwrap();assert!(f.transform(&packet).is_err());
        f.reset(Epoch(1)).unwrap();assert!(f.transform(&packet).is_err());
        drop((out,packet));assert_eq!(budget.used(),0);
    }

    #[test]
    fn actual_hevc_registry_preserves_timing_and_parameter_sets(){
        fn hex(s:&str)->Vec<u8>{(0..s.len()).step_by(2).map(|i|u8::from_str_radix(&s[i..i+2],16).unwrap()).collect()}
        let sets=[hex("40010c01ffff01600000030090000003000003001e928090"),
                  hex("42010101600000030090000003000003001ea0208105964a924caf0168080000030008000003002840"),
                  hex("4401c172b42240")];
        let mut hvcc=hex("0101600000009000000000001ef000fcfdf8f800000f03");
        for (i,n) in sets.iter().enumerate(){hvcc.push(32+i as u8);hvcc.extend_from_slice(&[0,1]);hvcc.extend_from_slice(&(n.len() as u16).to_be_bytes());hvcc.extend_from_slice(n);}
        let c=BsfCatalog::new().unwrap();let budget=MemoryBudget::new(2048);
        let mut f=c.open_hevc("hevc_mp4toannexb",&hvcc,budget.clone(),StreamId(5),Epoch(1)).unwrap();
        let base=TimeBase::new(1,25).unwrap();
        let input=[0,0,0,3,0x28,1,0xa0];
        let header=PacketHeader{pts:Some(Timestamp::new(7,base)),dts:Some(Timestamp::new(6,base)),duration:Some(Timestamp::new(1,base)),..Default::default()};
        let packet=Packet::new(StreamId(5),Epoch(1),SharedBytes::copy_from_slice(&budget,&input).unwrap(),header,Default::default()).unwrap();
        let out=f.transform(&packet).unwrap();
        let mut expected=Vec::new();for n in sets.iter().map(Vec::as_slice).chain(std::iter::once(&input[4..])){expected.extend_from_slice(&[0,0,0,1]);expected.extend_from_slice(n);}
        assert_eq!(out.payload().as_slice(),expected);assert_eq!((out.pts(),out.dts(),out.duration()),(header.pts,header.dts,header.duration));
        f.finish().unwrap();assert!(f.transform(&packet).is_err());assert!(f.reset(Epoch(1)).is_err());f.reset(Epoch(2)).unwrap();assert!(f.transform(&packet).is_err());
        assert_eq!(packet.payload().as_slice(),&input);drop((packet,out));assert_eq!(budget.used(),0);
    }

}
