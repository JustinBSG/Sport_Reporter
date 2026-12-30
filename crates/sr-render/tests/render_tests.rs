use std::io::{Cursor, Read};
use std::time::Duration;

use resvg::tiny_skia;
use sr_render::{
    decode_request, decode_response, encode_request, encode_response, escape_xml,
    parse_idle_timeout_ms, read_frame_async, read_frame_sync, run_render_worker_with_io,
    svg_to_png_direct, write_frame_async, write_frame_sync, RenderError, WorkerRequest,
    WorkerResponse, DEFAULT_WORKER_IDLE_TIMEOUT, MAX_FRAME_LEN,
};

const PNG_MAGIC: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];

const SAMPLE_SVG_TEXT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60"><rect width="120" height="60" fill="#1e2124"/><text x="60" y="36" text-anchor="middle" font-family="DejaVu Sans, Arial, Helvetica, sans-serif" font-size="16" font-weight="700" fill="#f2f3f5">ALPHA</text></svg>"##;

#[test]
fn escape_xml_matches_ts_parity() {
    assert_eq!(escape_xml(""), "");
    assert_eq!(escape_xml("plain text 123"), "plain text 123");
    assert_eq!(escape_xml("Café 日本語"), "Café 日本語");
    assert_eq!(
        escape_xml(r#"<team name="A & B">'win'</team>"#),
        "&lt;team name=&quot;A &amp; B&quot;&gt;&apos;win&apos;&lt;/team&gt;"
    );
    assert_eq!(escape_xml("&<>\"'"), "&amp;&lt;&gt;&quot;&apos;");
}

#[test]
fn parse_idle_timeout_handles_valid_and_invalid_values() {
    assert_eq!(parse_idle_timeout_ms(None), DEFAULT_WORKER_IDLE_TIMEOUT);
    assert_eq!(parse_idle_timeout_ms(Some("")), DEFAULT_WORKER_IDLE_TIMEOUT);
    assert_eq!(
        parse_idle_timeout_ms(Some("0")),
        DEFAULT_WORKER_IDLE_TIMEOUT
    );
    assert_eq!(
        parse_idle_timeout_ms(Some("-10")),
        DEFAULT_WORKER_IDLE_TIMEOUT
    );
    assert_eq!(
        parse_idle_timeout_ms(Some("abc")),
        DEFAULT_WORKER_IDLE_TIMEOUT
    );
    assert_eq!(
        parse_idle_timeout_ms(Some(" 250 ")),
        Duration::from_millis(250)
    );
}

#[test]
fn svg_to_png_direct_renders_dimensions_and_font_pixels() {
    let png = svg_to_png_direct(SAMPLE_SVG_TEXT).expect("direct render succeeds");
    assert!(png.len() > 24);
    assert_eq!(&png[..8], &PNG_MAGIC);

    let width = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let height = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    assert_eq!((width, height), (120, 60));

    let pixmap = tiny_skia::Pixmap::decode_png(&png).expect("PNG decodes cleanly");
    assert_eq!((pixmap.width(), pixmap.height()), (120, 60));

    let fg_pixels = pixmap
        .pixels()
        .iter()
        .filter(|px| {
            // Background is solid #1e2124 (30, 33, 36, 255). Text pixels must stand out clearly.
            px.alpha() > 0 && (px.red() > 80 || px.green() > 80 || px.blue() > 80)
        })
        .count();
    assert!(
        fg_pixels > 50,
        "expected rendered text pixels from loaded font, found only {fg_pixels}"
    );
}

#[test]
fn svg_to_png_direct_rejects_malformed_and_zero_dimension_svgs() {
    assert!(matches!(
        svg_to_png_direct("<svg><unclosed>"),
        Err(RenderError::InvalidSvg(_))
    ));
    assert!(matches!(
        svg_to_png_direct(r#"<svg xmlns="http://www.w3.org/2000/svg" width="0" height="50"/>"#),
        Err(RenderError::InvalidSvg(_) | RenderError::InvalidDimensions { .. })
    ));
}

#[test]
fn protocol_request_and_response_round_trip() {
    let req = WorkerRequest::Render {
        id: 42,
        svg: SAMPLE_SVG_TEXT.to_owned(),
    };
    let encoded = encode_request(&req).expect("encode render request");
    let mut framed_buf = Vec::new();
    write_frame_sync(&mut framed_buf, &encoded).expect("sync write frame");
    let mut cursor = Cursor::new(framed_buf);
    let body = read_frame_sync(&mut cursor)
        .expect("read frame")
        .expect("non-eof");
    assert_eq!(decode_request(&body).expect("decode render request"), req);
    assert_eq!(read_frame_sync(&mut cursor).expect("clean eof"), None);

    let shutdown = WorkerRequest::Shutdown { id: 99 };
    let encoded_shutdown = encode_request(&shutdown).expect("encode shutdown");
    let body = read_frame_sync(&mut Cursor::new(encoded_shutdown))
        .expect("read shutdown")
        .expect("non-eof");
    assert_eq!(decode_request(&body).expect("decode shutdown"), shutdown);

    let ok_resp = WorkerResponse::Ok {
        id: 42,
        pid: 12345,
        png: vec![0x89, 0x50, 0x4E, 0x47, 0x00, 0xFF],
    };
    let encoded_ok = encode_response(&ok_resp).expect("encode ok response");
    let body = read_frame_sync(&mut Cursor::new(encoded_ok))
        .expect("read ok")
        .expect("non-eof");
    assert_eq!(decode_response(&body).expect("decode ok"), ok_resp);

    let err_resp = WorkerResponse::Error {
        id: 43,
        pid: 12345,
        message: "invalid SVG: unexpected EOF".to_owned(),
    };
    let encoded_err = encode_response(&err_resp).expect("encode error response");
    let body = read_frame_sync(&mut Cursor::new(encoded_err))
        .expect("read err")
        .expect("non-eof");
    assert_eq!(decode_response(&body).expect("decode err"), err_resp);
}

#[test]
fn protocol_rejects_malformed_frames() {
    assert!(read_frame_sync(&mut Cursor::new(vec![1u8, 2])).is_err());

    let zero_len = 0u32.to_le_bytes();
    assert!(read_frame_sync(&mut Cursor::new(zero_len)).is_err());

    let too_big = ((MAX_FRAME_LEN as u32) + 1).to_le_bytes();
    assert!(read_frame_sync(&mut Cursor::new(too_big)).is_err());

    let short_body = [5u8, 0, 0, 0, 1, 2, 3];
    assert!(read_frame_sync(&mut Cursor::new(short_body)).is_err());

    assert!(decode_request(&[1, 0, 0, 0]).is_err());
    assert!(decode_request(&[99, 1, 0, 0, 0]).is_err());
    assert!(decode_request(&[2, 1, 0, 0, 0, b'x']).is_err());
    assert!(decode_request(&[1, 1, 0, 0, 0, 0xFF, 0xFE]).is_err());

    assert!(decode_response(&[0, 1, 2, 3]).is_err());
    assert!(decode_response(&[9, 1, 0, 0, 0, 2, 0, 0, 0]).is_err());
    assert!(decode_response(&[1, 1, 0, 0, 0, 2, 0, 0, 0, 0xFF]).is_err());
}

#[tokio::test]
async fn protocol_async_round_trip_and_eof() {
    let req = WorkerRequest::Render {
        id: 7,
        svg: "<svg/>".to_owned(),
    };
    let framed = encode_request(&req).expect("encode");
    let (mut writer, mut reader) = tokio::io::duplex(128);
    write_frame_async(&mut writer, &framed)
        .await
        .expect("async write");
    drop(writer);

    let frame = read_frame_async(&mut reader)
        .await
        .expect("async read")
        .expect("non-eof");
    assert_eq!(decode_request(&frame).expect("decode"), req);
    assert_eq!(read_frame_async(&mut reader).await.expect("eof"), None);
}

#[test]
fn worker_loop_handles_render_error_recovery_and_shutdown() {
    let mut input = Vec::new();
    input.extend_from_slice(
        &encode_request(&WorkerRequest::Render {
            id: 1,
            svg: "<svg><broken>".to_owned(),
        })
        .expect("encode bad"),
    );
    input.extend_from_slice(
        &encode_request(&WorkerRequest::Render {
            id: 2,
            svg: SAMPLE_SVG_TEXT.to_owned(),
        })
        .expect("encode good"),
    );
    input.extend_from_slice(
        &encode_request(&WorkerRequest::Shutdown { id: 3 }).expect("encode shutdown"),
    );

    let mut output = Vec::new();
    run_render_worker_with_io(Cursor::new(input), &mut output, Duration::from_secs(5))
        .expect("worker loop exits cleanly on shutdown");

    let mut reader = Cursor::new(output);
    let r1 = decode_response(&read_frame_sync(&mut reader).unwrap().unwrap()).unwrap();
    match r1 {
        WorkerResponse::Error { id, pid, message } => {
            assert_eq!(id, 1);
            assert_eq!(pid, std::process::id());
            assert!(!message.is_empty());
        }
        other => panic!("expected error response, got {other:?}"),
    }

    let r2 = decode_response(&read_frame_sync(&mut reader).unwrap().unwrap()).unwrap();
    match r2 {
        WorkerResponse::Ok { id, pid, png } => {
            assert_eq!(id, 2);
            assert_eq!(pid, std::process::id());
            assert_eq!(&png[..8], &PNG_MAGIC);
            assert_eq!(png, svg_to_png_direct(SAMPLE_SVG_TEXT).unwrap());
        }
        other => panic!("expected ok response, got {other:?}"),
    }

    let mut trailing = Vec::new();
    reader.read_to_end(&mut trailing).unwrap();
    assert!(trailing.is_empty());
}

#[test]
fn fast_png_encoder_handles_opaque_rgb24_and_translucent_rgba32() {
    use sr_render::png_enc::{encode_pixmap_fast, RowFilter};

    let mut row_buf = Vec::new();
    let mut out = Vec::new();

    // Opaque 7x5 odd-width pixmap -> must emit color_type = 2 (RGB24) and decode pixel-exact.
    let mut opaque = tiny_skia::Pixmap::new(7, 5).expect("opaque pixmap");
    for y in 0..5u32 {
        for x in 0..7u32 {
            let idx = ((y * 7 + x) * 4) as usize;
            let data = opaque.data_mut();
            data[idx] = (x * 35) as u8;
            data[idx + 1] = (y * 50) as u8;
            data[idx + 2] = ((x + y) * 20) as u8;
            data[idx + 3] = 255;
        }
    }
    encode_pixmap_fast(opaque.as_ref(), RowFilter::Sub, &mut row_buf, &mut out)
        .expect("encode opaque");
    assert_eq!(&out[..8], &PNG_MAGIC);
    assert_eq!(
        out[25], 2,
        "opaque pixmap must encode as RGB24 (color_type=2)"
    );
    let dec = tiny_skia::Pixmap::decode_png(&out).expect("decode opaque");
    assert_eq!(dec.data(), opaque.data());

    // Translucent 7x5 pixmap -> must fall back to color_type = 6 (RGBA32) and preserve alpha.
    let mut trans = opaque.clone();
    trans.data_mut()[0] = 64;
    trans.data_mut()[1] = 32;
    trans.data_mut()[2] = 16;
    trans.data_mut()[3] = 128;
    encode_pixmap_fast(trans.as_ref(), RowFilter::Sub, &mut row_buf, &mut out)
        .expect("encode translucent");
    assert_eq!(&out[..8], &PNG_MAGIC);
    assert_eq!(
        out[25], 6,
        "translucent pixmap must encode as RGBA32 (color_type=6)"
    );
    let dec_t = tiny_skia::Pixmap::decode_png(&out).expect("decode translucent");
    assert_eq!(dec_t.data(), trans.data());
}

#[test]
fn hybrid_band_render_preserves_hv_strokes_gradients_and_text_1200x675() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="675">
<defs>
  <radialGradient id="bg" cx="50%" cy="50%" r="70%">
    <stop offset="0%" stop-color="#4a080f"/>
    <stop offset="100%" stop-color="#070203"/>
  </radialGradient>
</defs>
<rect width="1200" height="675" fill="url(#bg)"/>
<line x1="600" y1="0" x2="600" y2="675" stroke="#ffffff" stroke-width="2"/>
<line x1="0" y1="338" x2="1200" y2="338" stroke="#ffffff" stroke-width="2"/>
<rect x="100" y="100" width="400" height="120" fill="#000000" fill-opacity="0.5"/>
<text x="300" y="170" text-anchor="middle" font-family="DejaVu Sans, Arial, Helvetica, sans-serif" font-size="36" font-weight="700" fill="#ffffff">TEST 123</text>
</svg>"##;

    let png = svg_to_png_direct(svg).expect("hybrid render succeeds");
    assert_eq!(&png[..8], &PNG_MAGIC);
    assert_eq!(
        u32::from_be_bytes([png[16], png[17], png[18], png[19]]),
        1200
    );
    assert_eq!(
        u32::from_be_bytes([png[20], png[21], png[22], png[23]]),
        675
    );
    assert_eq!(png[25], 2, "opaque 1200x675 chart should encode as RGB24");

    let dec = tiny_skia::Pixmap::decode_png(&png).expect("decode hybrid PNG");
    // Vertical line at x=600 and horizontal line at y=338 must be bright white (not dropped).
    let v_px = dec.pixel(600, 100).unwrap();
    assert!(v_px.red() > 240 && v_px.green() > 240 && v_px.blue() > 240);
    let h_px = dec.pixel(200, 338).unwrap();
    assert!(h_px.red() > 240 && h_px.green() > 240 && h_px.blue() > 240);
}

#[test]
fn hidden_full_bleed_rect_clears_reused_pixmap_and_malformed_batch_count_errors() {
    use sr_render::{RenderEngine, OP_RENDER_BATCH};

    let engine = RenderEngine::new();
    let solid_red = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="675"><rect width="1200" height="675" fill="#ff0000"/></svg>"##;
    let hidden_bg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="675"><rect width="1200" height="675" fill="#00ff00" visibility="hidden"/></svg>"##;
    let _ = engine.svg_to_png(solid_red).expect("first render");
    let png = engine.svg_to_png(hidden_bg).expect("second render");
    let dec = tiny_skia::Pixmap::decode_png(&png).expect("decode second render");
    assert_eq!(
        dec.pixel(600, 337).unwrap().alpha(),
        0,
        "hidden full-bleed rect must not leak previous pixmap"
    );

    // Malformed OP_RENDER_BATCH with huge count must return WorkerIo instead of OOM.
    let mut frame = Vec::new();
    frame.extend_from_slice(&9u32.to_le_bytes()); // body len = 1 op + 4 id + 4 count
    frame.push(OP_RENDER_BATCH);
    frame.extend_from_slice(&1u32.to_le_bytes());
    frame.extend_from_slice(&u32::MAX.to_le_bytes());
    let mut out = Vec::new();
    let err = run_render_worker_with_io(Cursor::new(frame), &mut out, Duration::from_secs(5))
        .expect_err("oversized batch count must fail");
    assert!(matches!(err, RenderError::WorkerIo(_)), "got {err:?}");
}

#[test]
fn render_engine_seq_and_batch_are_bit_exact_vs_resvg_reference() {
    use resvg::usvg;
    use sr_render::font::{global_font_config, global_font_database};
    use sr_render::RenderEngine;

    let engine = RenderEngine::new();
    let cfg = global_font_config();
    let db = global_font_database();
    let resolver = usvg::FontdbResolver::new(move || db);
    let opt = usvg::Options {
        font_family: cfg.default_font_family.to_owned(),
        ..usvg::Options::default()
    };
    let resolvers = usvg::Resolvers {
        font: &resolver,
        ..usvg::Resolvers::default()
    };

    let synthetic_cases = [
        // 4-stop diagonal linear gradient + translucent polygons + shadow + 2-stop & 3-stop rects + text
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="675">
<defs>
  <linearGradient id="bg4" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#3a3322"/><stop offset="28%" stop-color="#141310"/><stop offset="68%" stop-color="#221e14"/><stop offset="100%" stop-color="#5c5033"/></linearGradient>
  <linearGradient id="beam" x1="0" y1="0" x2="1" y2="0.6"><stop offset="0%" stop-color="#c5b283" stop-opacity="0.28"/><stop offset="55%" stop-color="#c5b283" stop-opacity="0"/></linearGradient>
  <linearGradient id="hdr" x1="0" y1="0" x2="1" y2="0"><stop offset="0%" stop-color="#1b1b19"/><stop offset="70%" stop-color="#26241f"/><stop offset="100%" stop-color="#332f26"/></linearGradient>
</defs>
<rect width="1200" height="675" fill="url(#bg4)"/>
<polygon points="0,0 560,0 180,675 0,675" fill="url(#beam)"/>
<rect x="76" y="62" width="1048" height="551" fill="#000000" fill-opacity="0.48"/>
<rect x="392" y="62" width="732" height="162" fill="url(#hdr)"/>
<line x1="392" y1="62" x2="392" y2="613" stroke="#2b2924" stroke-width="1"/>
<text x="600" y="160" text-anchor="middle" font-family="DejaVu Sans, Arial, Helvetica, sans-serif" font-size="36" font-weight="700" fill="#ffffff">EXACT LINEAR</text>
</svg>"##,
        // 3-stop radial gradient + 2-stop vertical translucent gradient + non-uniform stops + H/V strokes
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="675">
<defs>
  <radialGradient id="glow" cx="50%" cy="62%" r="68%">
    <stop offset="0%" stop-color="#4a080f"/>
    <stop offset="48%" stop-color="#1d0407"/>
    <stop offset="100%" stop-color="#070203"/>
  </radialGradient>
  <linearGradient id="stage" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0%" stop-color="#d61f26" stop-opacity="0"/>
    <stop offset="100%" stop-color="#d61f26" stop-opacity="0.20"/>
  </linearGradient>
  <radialGradient id="back" cx="50%" cy="38%" r="58%">
    <stop offset="0%" stop-color="#d61f26" stop-opacity="0.34"/>
    <stop offset="60%" stop-color="#220508" stop-opacity="0.92"/>
    <stop offset="100%" stop-color="#0b0506" stop-opacity="1"/>
  </radialGradient>
</defs>
<rect width="1200" height="675" fill="url(#glow)"/>
<rect x="0" y="510" width="1200" height="165" fill="url(#stage)"/>
<rect x="52" y="42" width="404" height="284" fill="url(#back)"/>
<line x1="0" y1="542" x2="1200" y2="542" stroke="#d61f26" stroke-opacity="0.11" stroke-width="1"/>
<line x1="600" y1="0" x2="600" y2="675" stroke="#ffffff" stroke-opacity="0.5" stroke-width="1"/>
<text x="600" y="340" text-anchor="middle" font-family="DejaVu Sans, Arial, Helvetica, sans-serif" font-size="36" font-weight="700" fill="#ffffff">EXACT RADIAL</text>
</svg>"##,
        // Translucent RGBA canvas
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="200">
<defs>
  <linearGradient id="tg" x1="0" y1="0" x2="1" y2="0">
    <stop offset="0%" stop-color="#ff0080" stop-opacity="0.2"/>
    <stop offset="100%" stop-color="#0080ff" stop-opacity="0.8"/>
  </linearGradient>
</defs>
<rect width="400" height="200" fill="url(#tg)"/>
</svg>"##,
    ];

    let refs: Vec<&str> = synthetic_cases.to_vec();
    let batch = engine.render_batch(&refs);
    for (i, svg) in refs.iter().enumerate() {
        let tree = usvg::Tree::from_str(svg, &opt, &resolvers).expect("ref parse");
        let w = tree.size().width().round() as u32;
        let h = tree.size().height().round() as u32;
        let mut ref_pm = tiny_skia::Pixmap::new(w, h).expect("ref pixmap");
        resvg::render(&tree, tiny_skia::Transform::default(), &mut ref_pm.as_mut());

        let seq_png = engine.svg_to_png(svg).expect("seq render");
        let batch_png = batch[i].as_ref().expect("batch render");
        assert_eq!(
            seq_png.len(),
            batch_png.len(),
            "case {i} seq vs batch byte length mismatch"
        );
        assert_eq!(&seq_png, batch_png, "case {i} seq vs batch bytes differ");

        let dec = tiny_skia::Pixmap::decode_png(&seq_png).expect("decode seq png");
        let mut diff_px = 0usize;
        let mut max_delta = 0u8;
        for (a, b) in dec
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(ref_pm.data().as_chunks::<4>().0.iter())
        {
            if a != b {
                diff_px += 1;
                for c in 0..4 {
                    max_delta = max_delta.max(a[c].abs_diff(b[c]));
                }
            }
        }
        assert_eq!(
            (diff_px, max_delta),
            (0, 0),
            "case {i} differed from reference resvg::render"
        );
    }
}
