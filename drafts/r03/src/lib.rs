#![forbid(unsafe_code)]
//! Isolated R03 native-codec preparation. No release or parity claim.
use fm_core::{MemoryBudget, Result};
use fm_core::provider::{Catalog,CatalogBuilder};
pub mod pcm;
pub mod g711;
pub mod ima;
pub mod adts;
pub mod parser;
pub const MAX_PACKET_BYTES:usize=4096;
pub fn catalog(budget:&MemoryBudget)->Result<Catalog>{
    let mut b=CatalogBuilder::new();
    pcm::register(&mut b,budget)?;
    ffv1_configured41::register(&mut b,budget)?;
    ffv1_grid2_45::register(&mut b,budget)?;
    ffv1_grid2_high46::register(&mut b,budget)?;
    ffv1_grid2_rgb47::register(&mut b,budget)?;
    ffv1_configured42210_43::register(&mut b,budget)?;
    ffv1_configured42010_44::register(&mut b,budget)?;
    ffv1_configured44416_44::register(&mut b,budget)?;
    g711::register(&mut b,budget)?;
    ima::register(&mut b,budget)?;
    adpcm_dk4_14::register(&mut b,budget)?;
    adpcm_dk3_39::register(&mut b,budget)?;
    adpcm_thp41::register(&mut b,budget)?;
    adpcm_yamaha14::register(&mut b,budget)?;
    adpcm_adx38::register(&mut b,budget)?;
    adpcm_argo39::register(&mut b,budget)?;
    adpcm_afc40::register(&mut b,budget)?;
    adpcm_ima_mtf72::register(&mut b,budget)?;
    adpcm_aica41::register(&mut b,budget)?;
    adpcm_dtk42::register(&mut b,budget)?;
    adpcm_maxis43::register(&mut b,budget)?;
    adpcm_xas44::register(&mut b,budget)?;
    adpcm_dat445::register(&mut b,budget)?;
    adpcm_cunning46::register(&mut b,budget)?;
    adpcm_sbpro47::register(&mut b,budget)?;
    adpcm_ea_r48::register(&mut b,budget)?;
    adpcm_ea49::register(&mut b,budget)?;
    roq_encode53::register(&mut b,budget)?;
    interplay_dpcm59::register(&mut b,budget)?;
    roq_dpcm52::register(&mut b,budget)?;
    s302m_hires56::register(&mut b,budget)?;
    s302m55::register(&mut b,budget)?;
    bluray_pcm62::register(&mut b,budget)?;
    dvda_pcm79::register(&mut b,budget)?;
    dvaudio83::register(&mut b,budget)?;
    dsd84::register(&mut b,budget)?;
    hcom85::register(&mut b,budget)?;
    smackaud86::register(&mut b,budget)?;
    adpcm_vima87::register(&mut b,budget)?;
    shorten88::register(&mut b,budget)?;
    dvd_pcm63::register(&mut b,budget)?;
    dfpwm54::register(&mut b,budget)?;
    wady_60::register(&mut b,budget)?;
    sol_61::register(&mut b,budget)?;
    sbc81::register(&mut b,budget)?;
    qoa68::register(&mut b,budget)?;
    ws_snd1_71::register(&mut b,budget)?;
    adpcm_xmd74::register(&mut b,budget)?;
    dsicinaudio76::register(&mut b,budget)?;
    vmd_audio78::register(&mut b,budget)?;
    adpcm_mtaf80::register(&mut b,budget)?;
    bmv_audio76::register(&mut b,budget)?;
    adpcm_agm75::register(&mut b,budget)?;
    adpcm_ima_moflex75::register(&mut b,budget)?;
    adpcm_ima_xbox77::register(&mut b,budget)?;
    adpcm_ima_rad74::register(&mut b,budget)?;
    xan_dpcm70::register(&mut b,budget)?;
    gremlin_66::register(&mut b,budget)?;
    derf_58::register(&mut b,budget)?;
    cbd2_57::register(&mut b,budget)?;
    sdx2_51::register(&mut b,budget)?;
    adpcm_zork50::register(&mut b,budget)?;
    adpcm_amv18::register(&mut b,budget)?;
    adpcm_swf38::register(&mut b,budget)?;
    adpcm_alp18::register(&mut b,budget)?;
    adpcm_ws19::register(&mut b,budget)?;
    adpcm_apm20::register(&mut b,budget)?;
    adpcm_oki21::register(&mut b,budget)?;
    adpcm_ea42::register(&mut b,budget)?;
    adpcm_ct21::register(&mut b,budget)?;
    adpcm_smjpeg20::register(&mut b,budget)?;
    ima_encode::register(&mut b,budget)?;
    gsm_encode33::register(&mut b,budget)?;
    gsm_decode34::register(&mut b,budget)?;
    psx34::register(&mut b,budget)?;
    psx_encode35::register(&mut b,budget)?;
    xa35::register(&mut b,budget)?;
    h261_ip_encode34::register(&mut b,budget)?;
    h261_ip_decode35::register(&mut b,budget)?;
    flac::register(&mut b,budget)?;
    msadpcm::register(&mut b,budget)?;
    tta::register(&mut b,budget)?;
    ima_qt::register(&mut b,budget)?;
    alac::register(&mut b,budget)?;
    text_subtitle::register(&mut b,budget)?;
    pgs_decode49::register(&mut b,budget)?;
    mpeg_audio_decode::register(&mut b,budget)?;
    aac_decode::register(&mut b,budget)?;
    vorbis_decode::register(&mut b,budget)?;
    rawvideo::register(&mut b,budget)?;
    video::register_images(&mut b,budget)?;
    mpeg_sequence20::register(&mut b,budget)?;
    av1_encode::register(&mut b,budget)?;
    av1_decode11::register(&mut b,budget)?;
    av1_sequence09::register(&mut b,budget)?;
    av1_hierarchical30::register(&mut b,budget)?;
    av1_hierarchical_decode31::register(&mut b,budget)?;
    vvc_geometry31::register(&mut b,budget)?;
    prores31::register(&mut b,budget)?;
    prores444_48::register(&mut b,budget)?;
    prores_alpha49::register(&mut b,budget)?;
    msrle40::register(&mut b,budget)?;
    huffyuv43::register(&mut b,budget)?;
    tscc87::register(&mut b,budget)?;
    bfi86::register(&mut b,budget)?;
    vmnc85::register(&mut b,budget)?;
    qpeg84::register(&mut b,budget)?;
    anm83::register(&mut b,budget)?;
    imx82::register(&mut b,budget)?;
    roq_temporal81::register(&mut b,budget)?;
    zmbv_temporal47::register(&mut b,budget)?;
    qtrle_temporal57::register(&mut b,budget)?;
    qtrle_encode59::register(&mut b,budget)?;
    cscd_temporal61::register(&mut b,budget)?;
    cscd_encode62::register(&mut b,budget)?;
    fraps_huff63::register(&mut b,budget)?;
    ffvhuff44::register(&mut b,budget)?;
    ffvhuff10_45::register(&mut b,budget)?;
    ffvhuff_pred48::register(&mut b,budget)?;
    utvideo49::register(&mut b,budget)?;
    utvideo_multi50::register(&mut b,budget)?;
    smc42::register(&mut b,budget)?;
    h264_encode09::register(&mut b,budget)?;
    h264_sequence11::register(&mut b,budget)?;
    h264_high_encode55::register(&mut b,budget)?;
    h264_main_b2_gop59::register(&mut b,budget)?;
    h264_main_bpyramid71::register(&mut b,budget)?;
    h264_high_b2_gop58::register(&mut b,budget)?;
    h264_main_b2_encode57::register(&mut b,budget)?;
    h264_b_encode56::register(&mut b,budget)?;
    h264_decode09::register(&mut b,budget)?;
    h264_sequence_decode12::register(&mut b,budget)?;
    vp9_sequence12::register(&mut b,budget)?;
    vp8_altref_decode63::register(&mut b,budget)?;
    vp8_altref_encode62::register(&mut b,budget)?;
    vp9_altref_encode61::register(&mut b,budget)?;
    vp9_temporal_decode32::register(&mut b,budget)?;
    dolby12::register(&mut b,budget)?;
    opus09::register(&mut b,budget)?;
    opus_encode11::register(&mut b,budget)?;
    hevc_rext_decode65::register(&mut b,budget)?;
    hevc_rext64::register(&mut b,budget)?;
    hevc_decode10::register(&mut b,budget)?;
    hevc_sequence13::register(&mut b,budget)?;
    hevc_b32::register(&mut b,budget)?;
    hevc_b_pyramid34::register(&mut b,budget)?;
    hevc_b_pyramid52::register(&mut b,budget)?;
    hevc_b_pyramid53::register(&mut b,budget)?;
    hevc_rext_pyramid81::register(&mut b,budget)?;
    hevc_b_pyramid54::register(&mut b,budget)?;
    hevc_multiref35::register(&mut b,budget)?;
    av1_sequence_decode13::register(&mut b,budget)?;
    vp8_sequence13::register(&mut b,budget)?;
    aac_encode10::register(&mut b,budget)?;
    mp3_encode10::register(&mut b,budget)?;
    h264_b2_decode60::register(&mut b,budget)?;
    h264_b26::register(&mut b,budget)?;
    wavpack26::register(&mut b,budget)?;
    h263_ip27::register(&mut b,budget)?;
    h263_ip_encode33::register(&mut b,budget)?;
    ape27::register(&mut b,budget)?;
    vp8_sequence_encode27::register(&mut b,budget)?;
    hevc_sequence_encode28::register(&mut b,budget)?;
    hevc_pyramid_encode51::register(&mut b,budget)?;
    hevc_pyramid_encode50::register(&mut b,budget)?;
    mpeg4_ip28::register(&mut b,budget)?;
    mpeg4_ip_encode30::register(&mut b,budget)?;
    mpeg4_ipb32::register(&mut b,budget)?;
    dts28::register(&mut b,budget)?;
    dts_encode29::register(&mut b,budget)?;
    vorbis_encode29::register(&mut b,budget)?;
    theora28::register(&mut b,budget)?;
    theora_sequence29::register(&mut b,budget)?;
    Ok(b.freeze())
}

pub mod bsf;
pub mod video;
pub mod rawvideo;
pub mod pnm;
pub mod bmp;
pub mod qoi;
pub mod h264;
pub const MAX_VIDEO_BYTES:usize=16*1024*1024;
pub const MAX_CODED_VIDEO_BYTES:usize=24*1024*1024;
pub mod zlib;
pub mod png;
pub mod flac;
pub mod flac_decode;
pub mod flac_encode;
pub mod ima_encode;
pub const MAX_FLAC_FRAME_BYTES:usize=64*1024;
pub const MAX_FLAC_BLOCK_FRAMES:usize=4096;
pub mod msadpcm;
pub mod tga;
pub mod gif;
pub mod tiff;
pub mod hevc;
pub mod sgi;
pub mod pcx;
pub mod mpeg_audio;
pub mod mpeg2_extra;
pub mod tta;
pub mod jpeg_encode;
pub mod jpeg_decode;
pub mod ima_qt;
pub mod alac;
pub mod text_subtitle;
pub mod mpeg_audio_decode;
pub mod aac_decode;
pub mod vorbis_decode;
pub mod ac3_parser;
pub mod lossless_video08;
pub mod packed_video;
pub mod mpeg_video_parser08;
pub mod mpeg4_parser25;
pub mod av1_encode;
pub mod av1_sequence09;
pub mod h264_encode09;
pub mod h264_decode09;
pub mod opus09;
pub mod webp09;
pub mod hevc_decode10;
pub mod aac_encode10;
pub mod mp3_encode10;
pub mod vp9_decode10;
pub mod vp9_superframe11;
pub mod h264_sequence11;
pub mod h264_high_encode55;
pub mod h264_b_encode56;
pub mod h264_main_b2_encode57;
pub mod h264_high_b2_gop58;
pub mod h264_main_b2_gop59;
pub mod h264_main_bpyramid71;
pub mod opus_encode11;
pub mod vp8_decode11;
pub mod av1_decode11;
pub mod ffv1_11;
pub mod h264_sequence_decode12;
pub mod h264_parser12;
pub mod mpeg1_encode12;
pub mod vp9_sequence12;
pub mod dolby12;
pub mod eac3_parser13;
pub mod hevc_sequence13;
pub mod av1_sequence_decode13;
pub mod vp8_sequence13;
pub mod mpeg_intra_decode13;
pub mod webp_lossy13;
pub mod jpeg_progressive13;
pub mod pam13;
pub mod adpcm_dk4_14;
pub mod hevc_parser14;
pub mod adpcm_yamaha14;
pub mod adpcm_adx38;
pub mod adpcm_argo39;
pub mod adpcm_afc40;
pub mod adpcm_ima_mtf72;
pub mod adpcm_aica41;
pub mod adpcm_dtk42;
pub mod adpcm_maxis43;
pub mod adpcm_xas44;
pub mod adpcm_dat445;
pub mod adpcm_cunning46;
pub mod adpcm_sbpro47;
pub mod adpcm_ea_r48;
pub mod adpcm_ea49;
pub mod roq_encode53;
pub mod interplay_dpcm59;
pub mod roq_dpcm52;
pub mod s302m_hires56;
pub mod s302m55;
pub mod bluray_pcm62;
pub mod dvda_pcm79;
pub mod dvaudio83;
pub mod dsd84;
pub mod hcom85;
pub mod smackaud86;
pub mod adpcm_vima87;
pub mod shorten88;
pub mod dvd_pcm63;
pub mod dfpwm54;
pub mod wady_60;
pub mod sol_61;
pub mod sbc81;
pub mod qoa68;
pub mod ws_snd1_71;
pub mod adpcm_xmd74;
pub mod dsicinaudio76;
pub mod vmd_audio78;
pub mod adpcm_mtaf80;
pub mod bmv_audio76;
pub mod adpcm_agm75;
pub mod adpcm_ima_moflex75;
pub mod adpcm_ima_xbox77;
pub mod adpcm_ima_rad74;
pub mod xan_dpcm70;
pub mod gremlin_66;
pub mod derf_58;
pub mod cbd2_57;
pub mod sdx2_51;
pub mod adpcm_zork50;
pub mod pbm15;
pub mod sunrast15;
pub mod xbm15;
pub mod xwd16;
pub mod pgmyuv16;
pub mod adpcm_amv18;
pub mod adpcm_alp18;

pub mod adpcm_ws19;

pub mod adpcm_apm20;

pub mod mpeg_sequence20;

pub mod adpcm_smjpeg20;
pub mod wbmp20;

pub mod adpcm_oki21;

pub mod adpcm_ct21;

pub mod xpm21;

pub mod alias_pix22;

pub mod vbn22;

pub mod dpx23;

pub mod mszh51;
pub mod packed_rgb52;
pub mod packed_more53;
pub mod y411_54;
pub mod qtrle_temporal57;
pub mod qtrle_encode59;
pub mod cscd60;
pub mod cscd_temporal61;
pub mod cscd_encode62;
pub mod fraps_huff63;
pub mod vble64;
pub mod vc2_hq65;
pub mod vc2_hq_encode66;
pub mod cljr_encode55;
pub mod legacy_video56;
pub mod v210x23;

pub mod fits24;

pub mod avui24;

pub mod av1_parser25;

pub mod dts_parser25;

pub mod packet_bsf25;
pub mod setts55;
pub mod trim56;

pub mod h263_parser25;

pub mod extract_extra25;

pub mod av1_td25;

pub mod vp_parser25;

pub mod opus_parser25;

pub mod h264_b26;
pub mod h264_b2_decode60;
pub mod aud_bsf26;

pub mod vp8_encode26;
pub mod wavpack26;

pub mod mpeg4_h263_codec26;

pub mod ape27;
pub mod hevc_encode27;
pub mod vp8_sequence_encode27;
pub mod h263_ip27;

pub mod text_bsf27;

pub mod hevc_sequence_encode28;
pub mod hevc_pyramid_encode50;
pub mod hevc_pyramid_encode51;

pub mod mpeg4_ip28;

pub mod pcm_rechunk28;

pub mod dts28;

pub mod theora28;

pub mod hevc_main10_encode29;
pub mod hevc_rext64;
pub mod hevc_rext_decode65;
pub mod theora_sequence29;
pub mod metadata_bsf29;
pub mod dts_encode29;
pub mod vorbis_encode29;
pub mod vvc_encode29;

pub mod mpeg4_ip_encode30;
pub mod av1_hierarchical30;
pub mod vp9_merge30;
pub mod vvc_decode30;
pub mod mlp_parser30;
pub mod vvc_parser30;
pub mod vvc_aud53;
pub mod vvc_mp4toannexb54;

pub mod av1_hierarchical_decode31;
pub mod mpeg4_unpack31;
pub mod vvc_geometry31;
pub mod prores31;
pub mod prores444_48;
pub mod prores_alpha49;
pub mod vorbis_parser31;
pub mod flac_parser31;

pub mod prores_bsf32;
pub mod vp9_temporal_decode32;
pub mod vp9_altref_encode61;
pub mod vp8_altref_encode62;
pub mod vp8_altref_decode63;
pub mod hevc_b32;
pub mod mpeg4_ipb32;
pub mod jpeg2000_32;
pub mod h26132;

pub mod h263_ip_encode33;
pub mod j2k_parser33;
pub mod gsm_encode33;
pub mod h261_parser33;

pub mod gsm_decode34;
pub mod h261_ip_encode34;
pub mod hevc_b_pyramid34;
pub mod hevc_b_pyramid52;
pub mod hevc_b_pyramid53;
pub mod hevc_rext_pyramid81;
pub mod hevc_b_pyramid54;
pub mod gsm_parser34;
pub mod jpegapp34;
pub mod mjpeg2jpeg35;
pub mod mjpeg_parser35;
pub mod psx34;
pub mod psx_encode35;
pub mod xa35;
pub mod h261_ip_decode35;
pub mod hevc_multiref35;

pub mod sbc_parser36;
pub mod audio_parser84;
pub mod xma_parser86;
pub mod xbm_parser85;

pub mod mjpegadump37;

pub mod adpcm_swf38;

pub mod cinepak38;

pub mod adpcm_dk3_39;

pub mod msvideo1_39;

pub mod msrle40;

pub mod dvdsub_parser41;

pub mod adpcm_thp41;

pub mod rpza41;

pub mod ffv1_configured41;

pub mod dvbsub_parser42;

pub mod adpcm_ea42;

pub mod smc42;

pub mod ffv1_configured42210_43;

pub mod huffyuv43;

pub mod ffv1_configured42010_44;
pub mod ffv1_configured44416_44;

pub mod ffvhuff44;

pub mod ffvhuff10_45;
pub mod ffvhuff_pred48;
pub mod utvideo49;
pub mod utvideo_multi50;

pub mod ffv1_grid2_45;

pub mod av1_merge45;

pub mod ffv1_grid2_high46;

pub mod zmbv46;

pub mod av1_split46;

pub mod imxdump47;

pub mod ffv1_grid2_rgb47;

pub mod zmbv_temporal47;

pub mod pgs_merge48;

pub mod pgs_decode49;

pub mod eac3_core57;

pub mod dca_core58;

pub mod png_parser59;

pub mod aac_latm60;

pub mod dnxhd_parser61;

pub mod webp_parser62;

pub mod amr_parser63;

pub mod dirac_parser64;

pub mod cc436m65;

pub mod gif_parser66;

pub mod hapqa67;

pub mod hap68;

pub mod dv_marker68;

pub mod bmp_parser69;

pub mod g723_parser70;

pub mod adx_parser70;

pub mod image_parser71;

pub mod dpx_xwd_parser72;

pub mod qt8bps72;

pub mod sgirle73;

pub mod noise73;

pub mod side_data73;

pub mod aasc74;

pub mod g729_parser74;
pub mod ffv1_parser74;

pub mod flic75;

pub mod dovi_split75;

pub mod cdxl76;

pub mod h264_pps76;

pub mod m10177;

pub mod hdr_jxl_parser77;

pub mod vcr178;

pub mod vc1_parser78;

pub mod avs_parser79;
pub mod avs3_parser87;
pub mod ipu_parser88;

pub mod qdraw79;

pub mod roqvideo80;

pub mod truehd_core80;

pub mod jpegxs_parser80;

pub mod roq_temporal81;

pub mod dts2pts81;

pub mod imx82;

pub mod vp9_raw_reorder82;
pub mod showinfo83;
pub mod trace_headers85;
pub mod trace_avc86;
pub mod trace_hevc87;
pub mod trace_av1_88;

pub mod anm83;

pub mod qpeg84;

pub mod vmnc85;

pub mod bfi86;

pub mod tscc87;
