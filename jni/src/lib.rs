//! JNI entry points for `rs.phototools.PhotoNative`.
//!
//! The Kotlin UI owns picking, preview, and saving. This library only analyzes
//! a JPEG and exports the crop the UI already chose.

use jni::objects::{JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jbyteArray, jdouble, jint, jstring};
use jni::JNIEnv;
use photo_tools_core::{
    decode_rgb, detect_rgb, export, export_oriented, geometry, is_low_confidence,
    optimise_image_reporting, parse_request, with_avif_hook, ExportMode, OrientedRect, Rect,
    RgbImage,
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
                r#"{{"ok":true,{base},"x":{},"y":{},"width":{},"height":{},"angleDeg":{:.4},"orientedCx":{:.3},"orientedCy":{:.3},"orientedWidth":{:.3},"orientedHeight":{:.3},"ratio":{ratio},"confirmed":{},"weakEdge":{weak},"snapped":{},"aspect":{:.6},"confidence":{:.4},"lowConfidence":{}}}"#,
                found.rect.x,
                found.rect.y,
                found.rect.width,
                found.rect.height,
                found.angle_deg,
                found.oriented.cx,
                found.oriented.cy,
                found.oriented.width,
                found.oriented.height,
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
    let mode = parse_export_mode(mode)?;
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

#[no_mangle]
pub extern "system" fn Java_rs_phototools_PhotoNative_exportOriented<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    jpeg: JByteArray<'local>,
    cx: jdouble,
    cy: jdouble,
    width: jdouble,
    height: jdouble,
    angle_deg: jdouble,
    mode: jint,
) -> jbyteArray {
    match export_oriented_bytes(&mut env, jpeg, cx, cy, width, height, angle_deg, mode) {
        Ok(value) => value.into_raw(),
        Err(message) => {
            throw(&mut env, &message);
            std::ptr::null_mut()
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn export_oriented_bytes<'local>(
    env: &mut JNIEnv<'local>,
    jpeg: JByteArray<'local>,
    cx: jdouble,
    cy: jdouble,
    width: jdouble,
    height: jdouble,
    angle_deg: jdouble,
    mode: jint,
) -> Result<JByteArray<'local>, String> {
    if !cx.is_finite()
        || !cy.is_finite()
        || !width.is_finite()
        || !height.is_finite()
        || !angle_deg.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return Err("invalid oriented crop".into());
    }
    let bytes = env
        .convert_byte_array(jpeg)
        .map_err(|error| error.to_string())?;
    let mode = parse_export_mode(mode)?;
    let oriented = OrientedRect {
        cx,
        cy,
        width,
        height,
        angle_deg,
    };
    let encoded = export_oriented(&bytes, oriented, mode).map_err(|error| error.message)?;
    env.byte_array_from_slice(&encoded)
        .map_err(|error| error.to_string())
}

fn parse_export_mode(mode: jint) -> Result<ExportMode, String> {
    match mode {
        0 => Ok(ExportMode::Lossless),
        1 => Ok(ExportMode::ExactJpeg),
        2 => Ok(ExportMode::Png),
        other => Err(format!("unknown export mode {other}")),
    }
}

#[no_mangle]
pub extern "system" fn Java_rs_phototools_PhotoNative_optimise<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    image: JByteArray<'local>,
    options: JString<'local>,
    progress: JObject<'local>,
) -> jbyteArray {
    match optimise_packed(&mut env, image, options, progress) {
        Ok(value) => value.into_raw(),
        Err(message) => {
            throw(&mut env, &message);
            std::ptr::null_mut()
        }
    }
}

fn optimise_packed<'local>(
    env: &mut JNIEnv<'local>,
    image: JByteArray<'local>,
    options: JString<'local>,
    progress: JObject<'local>,
) -> Result<JByteArray<'local>, String> {
    let bytes = env
        .convert_byte_array(image)
        .map_err(|error| error.to_string())?;
    let spec = env
        .get_string(&options)
        .map_err(|error| error.to_string())?;
    let request = parse_request(spec.to_str().map_err(|error| error.to_string())?);
    let global = if progress.is_null() {
        None
    } else {
        Some(env.new_global_ref(&progress).map_err(|error| error.to_string())?)
    };
    // Encodes stay on this thread, so the JNIEnv pointer is only used on it.
    let env_ptr: *mut JNIEnv = env;
    let mut report = |message: &str| -> bool {
        let Some(global) = global.as_ref() else {
            return true;
        };
        let env = unsafe { &mut *env_ptr };
        let Ok(text) = env.new_string(message) else {
            return true;
        };
        match env.call_method(
            global.as_obj(),
            "onProgress",
            "(Ljava/lang/String;)Z",
            &[JValue::Object(&text)],
        ) {
            Ok(value) => value.z().unwrap_or(true),
            Err(_) => {
                let _ = env.exception_clear();
                true
            }
        }
    };
    let mut decode = |encoded: &[u8]| -> Result<RgbImage, String> {
        let env = unsafe { &mut *env_ptr };
        decode_with_bitmap(env, encoded)
    };
    let result = with_avif_hook(&mut decode, || {
        optimise_image_reporting(&bytes, &request, &mut report)
    })
    .map_err(|error| error.message)?;
    let json = format!(
        r#"{{"format":"{}","extension":"{}","mime":"{}","quality":{},"score":{:.4},"attempts":{},"reachedTarget":{},"keptOriginal":{},"width":{},"height":{},"inputBytes":{},"outputBytes":{},"message":"{}"}}"#,
        result.format,
        result.extension,
        result.mime,
        result.quality.map(|q| q.to_string()).unwrap_or_else(|| "null".into()),
        result.score,
        result.attempts,
        result.reached_target,
        result.kept_original,
        result.width,
        result.height,
        bytes.len(),
        result.bytes.len(),
        escape_json(&result.message),
    );
    let json_bytes = json.as_bytes();
    let mut packed = Vec::with_capacity(4 + json_bytes.len() + result.bytes.len());
    packed.extend_from_slice(&(json_bytes.len() as u32).to_be_bytes());
    packed.extend_from_slice(json_bytes);
    packed.extend_from_slice(&result.bytes);
    env.byte_array_from_slice(&packed)
        .map_err(|error| error.to_string())
}

fn escape_json(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

fn decode_with_bitmap(env: &mut JNIEnv, encoded: &[u8]) -> Result<RgbImage, String> {
    let class = env
        .find_class("rs/phototools/PhotoNative")
        .map_err(|error| error.to_string())?;
    let jbytes = env
        .byte_array_from_slice(encoded)
        .map_err(|error| error.to_string())?;
    let result = env
        .call_static_method(
            class,
            "decodeForOptimise",
            "([B)[B",
            &[JValue::Object(&jbytes)],
        )
        .map_err(|error| error.to_string())?;
    let array = result.l().map_err(|error| error.to_string())?;
    if array.is_null() {
        return Err("Android could not decode this image".into());
    }
    let packed = env
        .convert_byte_array(JByteArray::from(array))
        .map_err(|error| error.to_string())?;
    if packed.len() < 8 {
        return Err("Android returned a short image".into());
    }
    let width = u32::from_be_bytes([packed[0], packed[1], packed[2], packed[3]]);
    let height = u32::from_be_bytes([packed[4], packed[5], packed[6], packed[7]]);
    let data = packed[8..].to_vec();
    if data.len() != width as usize * height as usize * 3 {
        return Err("Android returned an unexpected image size".into());
    }
    Ok(RgbImage { width, height, data })
}
