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
