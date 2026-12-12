//! JNI entry points for `rs.phototools.PhotoNative`.
//!
//! The Kotlin UI owns picking, preview, and saving. This library only analyzes
//! a JPEG and exports the crop the UI already chose.

use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jbyteArray, jint, jstring};
use jni::JNIEnv;
use photo_tools_core::{
    decode_rgb, detect_rgb, export, geometry, is_low_confidence, ExportMode, Rect,
};

fn throw(env: &mut JNIEnv, message: &str) {
    let _ = env.throw_new("java/lang/RuntimeException", message);
}

#[no_mangle]
pub extern "system" fn Java_rs_phototools_PhotoNative_analyze<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    jpeg: JByteArray<'local>,
) -> jstring {
    match analyze(&mut env, jpeg) {
        Ok(value) => value.into_raw(),
        Err(message) => {
            throw(&mut env, &message);
            std::ptr::null_mut()
        }
    }
}

fn analyze<'local>(
    env: &mut JNIEnv<'local>,
    jpeg: JByteArray<'local>,
) -> Result<JString<'local>, String> {
    let bytes = env
        .convert_byte_array(jpeg)
        .map_err(|error| error.to_string())?;
    let json = analysis_json(&bytes)?;
    env.new_string(json).map_err(|error| error.to_string())
}

fn analysis_json(jpeg: &[u8]) -> Result<String, String> {
    let geom = geometry(jpeg).map_err(|error| error.message)?;
    let image = decode_rgb(jpeg).map_err(|error| error.message)?;
    let detection = detect_rgb(&image);
    let base = format!(
        r#""imageWidth":{},"imageHeight":{},"mcuWidth":{},"mcuHeight":{}"#,
        geom.width, geom.height, geom.mcu_width, geom.mcu_height
    );
    let json = match detection {
        Some(found) => {
            let ratio = match found.ratio {
                Some(ratio) => format!("\"{}\"", ratio.label()),
                None => "null".to_string(),
            };
            let weak = match found.weak_edge {
                Some(edge) => format!("\"{}\"", edge.as_str()),
                None => "null".to_string(),
            };
            format!(
                r#"{{"ok":true,{base},"x":{},"y":{},"width":{},"height":{},"ratio":{ratio},"confirmed":{},"weakEdge":{weak},"snapped":{},"aspect":{:.6},"confidence":{:.4},"lowConfidence":{}}}"#,
                found.rect.x,
                found.rect.y,
                found.rect.width,
                found.rect.height,
                found.confirmed,
                found.snapped,
                found.aspect,
                found.confidence,
                is_low_confidence(found.confidence),
            )
        }
        None => format!(r#"{{"ok":false,{base},"message":"No sharp rectangle found"}}"#),
    };
    Ok(json)
}

#[no_mangle]
pub extern "system" fn Java_rs_phototools_PhotoNative_export<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    jpeg: JByteArray<'local>,
    x: jint,
    y: jint,
    width: jint,
    height: jint,
    mode: jint,
) -> jbyteArray {
    match export_bytes(&mut env, jpeg, x, y, width, height, mode) {
        Ok(value) => value.into_raw(),
        Err(message) => {
            throw(&mut env, &message);
            std::ptr::null_mut()
        }
    }
}

fn export_bytes<'local>(
    env: &mut JNIEnv<'local>,
    jpeg: JByteArray<'local>,
    x: jint,
    y: jint,
    width: jint,
    height: jint,
    mode: jint,
) -> Result<JByteArray<'local>, String> {
    if x < 0 || y < 0 || width <= 0 || height <= 0 {
        return Err("crop must sit inside the image".into());
    }
    let bytes = env
        .convert_byte_array(jpeg)
        .map_err(|error| error.to_string())?;
    let mode = match mode {
        0 => ExportMode::Lossless,
        1 => ExportMode::ExactJpeg,
        2 => ExportMode::Png,
        other => return Err(format!("unknown export mode {other}")),
    };
    let rect = Rect {
        x: x as u32,
        y: y as u32,
        width: width as u32,
        height: height as u32,
    };
    let encoded = export(&bytes, rect, mode).map_err(|error| error.message)?;
    env.byte_array_from_slice(&encoded)
        .map_err(|error| error.to_string())
}
