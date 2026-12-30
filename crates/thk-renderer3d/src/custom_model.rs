use crate::geometry::SkinVertex;
use base64::Engine as _;
use glam::{Mat4, Vec2, Vec3};
use image::{Rgba, RgbaImage};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Component, Path};
use thk_core::models::CustomModelEngine;

pub const MAX_CUSTOM_MODEL_VERTICES: usize = 65_536;
pub const MAX_CUSTOM_MODEL_INDICES: usize = 98_304;
const MAX_CUSTOM_MODEL_CUBES: usize = MAX_CUSTOM_MODEL_VERTICES / 24;
const MAX_MODEL_FILE_BYTES: u64 = 64 * 1024 * 1024;
const CPM_MAGIC_HEADER: u8 = 0x53;

#[derive(Debug, Clone)]
pub struct CustomModelMeshData {
    pub vertices: Vec<SkinVertex>,
    pub indices: Vec<u32>,
    pub texture: RgbaImage,
    pub display_name: String,
    pub cube_count: usize,
}

#[derive(Debug, Clone)]
pub struct InspectedCustomModel {
    pub engine: CustomModelEngine,
    pub display_name: String,
    pub cube_count: usize,
    pub preview: Option<CustomModelMeshData>,
}

pub fn inspect_and_load_custom_model(path: &Path) -> Result<InspectedCustomModel, String> {
    let meta = fs::metadata(path)
        .map_err(|e| format!("Không thể đọc tệp model '{}': {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("Đường dẫn không phải là tệp: {}", path.display()));
    }
    if meta.len() == 0 {
        return Err("Tệp model 3D rỗng (0 byte)".into());
    }
    if meta.len() > MAX_MODEL_FILE_BYTES {
        return Err(format!(
            "Tệp model 3D quá lớn ({} MB, tối đa 64 MB)",
            meta.len() / (1024 * 1024)
        ));
    }

    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("custom_model")
        .to_string();

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "cpmmodel" => {
            let bytes = fs::read(path).map_err(|e| format!("Không thể đọc tệp CPM: {e}"))?;
            inspect_cpm_bytes(&bytes, &stem)
        }
        "bbmodel" => {
            let raw = fs::read_to_string(path)
                .map_err(|e| format!("Không thể đọc tệp Blockbench (.bbmodel): {e}"))?;
            let sibling_pngs = load_sibling_pngs(path);
            let mesh = parse_bbmodel_json(&raw, &stem, &sibling_pngs)?;
            Ok(InspectedCustomModel {
                engine: CustomModelEngine::Figura,
                display_name: mesh.display_name.clone(),
                cube_count: mesh.cube_count,
                preview: Some(mesh),
            })
        }
        "ysm" => inspect_ysm_or_zip(path, &stem, true),
        "zip" => inspect_ysm_or_zip(path, &stem, false),
        _ => Err(
            "Định dạng chưa hỗ trợ. Hãy chọn tệp .cpmmodel (CPM), .bbmodel / .zip (Figura) hoặc .ysm / .zip (Yes Steve Model)."
                .into(),
        ),
    }
}

pub fn inspect_cpm_bytes(
    bytes: &[u8],
    fallback_name: &str,
) -> Result<InspectedCustomModel, String> {
    if bytes.len() < 4 || bytes[0] != CPM_MAGIC_HEADER {
        return Err(
            "Tệp .cpmmodel không hợp lệ (thiếu header chuẩn 0x53 của Customizable Player Models)."
                .into(),
        );
    }
    let display_name = try_read_java_utf(&bytes[1..])
        .filter(|s| !s.trim().is_empty() && s.len() <= 120)
        .unwrap_or_else(|| fallback_name.to_string());
    Ok(InspectedCustomModel {
        engine: CustomModelEngine::Cpm,
        display_name,
        cube_count: 0,
        preview: None,
    })
}

fn try_read_java_utf(buf: &[u8]) -> Option<String> {
    if buf.len() < 2 {
        return None;
    }
    let len = u16::from_be_bytes([buf[0], buf[1]]) as usize;
    if len == 0 || len > 120 || buf.len() < 2 + len {
        return None;
    }
    let text = std::str::from_utf8(&buf[2..2 + len]).ok()?;
    if text
        .chars()
        .all(|c| !c.is_control() || c == ' ' || c == '\t')
    {
        Some(text.trim().to_string())
    } else {
        None
    }
}

fn validate_zip_entry_name(name: &str) -> Result<(), String> {
    if name.contains('\0') {
        return Err("Tệp nén chứa đường dẫn không hợp lệ".into());
    }
    for comp in Path::new(name).components() {
        match comp {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "Tệp nén chứa đường dẫn vượt cấp không an toàn: {name}"
                ));
            }
            Component::Normal(_) | Component::CurDir => {}
        }
    }
    Ok(())
}

fn inspect_ysm_or_zip(
    path: &Path,
    fallback_name: &str,
    allow_opaque_ysm: bool,
) -> Result<InspectedCustomModel, String> {
    let file =
        fs::File::open(path).map_err(|e| format!("Không thể mở tệp '{}': {e}", path.display()))?;
    let mut archive = match zip::ZipArchive::new(file) {
        Ok(arch) => arch,
        Err(_) if allow_opaque_ysm => {
            let meta = fs::metadata(path).map_err(|e| e.to_string())?;
            if meta.len() < 16 {
                return Err("Tệp .ysm quá nhỏ hoặc bị hỏng.".into());
            }
            return Ok(InspectedCustomModel {
                engine: CustomModelEngine::Ysm,
                display_name: fallback_name.to_string(),
                cube_count: 0,
                preview: None,
            });
        }
        Err(e) => return Err(format!("Tệp nén .zip không hợp lệ: {e}")),
    };

    let mut has_avatar_json = false;
    let mut has_ysm_json = false;
    let mut bbmodel_entries: Vec<String> = Vec::new();
    let mut geo_entries: Vec<String> = Vec::new();
    let mut cpm_entries: Vec<String> = Vec::new();
    let mut png_entries: Vec<String> = Vec::new();

    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("Lỗi đọc mục trong tệp nén: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("Lỗi đọc tên mục trong tệp nén: {e}"))?
            .into_owned();
        validate_zip_entry_name(&name)?;
        if entry.is_dir() {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let file_name = Path::new(&lower)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if file_name == "avatar.json" || file_name == "avatar.jsonc" {
            has_avatar_json = true;
        } else if file_name == "ysm.json" {
            has_ysm_json = true;
        }
        if lower.ends_with(".bbmodel") {
            bbmodel_entries.push(name);
        } else if lower.ends_with(".geo.json")
            || file_name == "main.json"
            || (lower.ends_with(".json") && lower.contains("/models/"))
        {
            geo_entries.push(name);
        } else if lower.ends_with(".cpmmodel") {
            cpm_entries.push(name);
        } else if lower.ends_with(".png") {
            png_entries.push(name);
        }
    }

    if !cpm_entries.is_empty() && !has_avatar_json && bbmodel_entries.is_empty() && !has_ysm_json {
        let mut buf = Vec::new();
        archive
            .by_name(&cpm_entries[0])
            .map_err(|e| e.to_string())?
            .take(MAX_MODEL_FILE_BYTES)
            .read_to_end(&mut buf)
            .map_err(|e| e.to_string())?;
        return inspect_cpm_bytes(&buf, fallback_name);
    }

    let png_map = load_zip_pngs(&mut archive, &png_entries);

    if has_avatar_json || !bbmodel_entries.is_empty() {
        let mut display_name = fallback_name.to_string();
        if let Some(avatar_name) = read_figura_avatar_name(&mut archive) {
            display_name = avatar_name;
        }
        let preview = bbmodel_entries.first().and_then(|entry_name| {
            let mut raw = String::new();
            archive
                .by_name(entry_name)
                .ok()?
                .take(16 * 1024 * 1024)
                .read_to_string(&mut raw)
                .ok()?;
            parse_bbmodel_json(&raw, &display_name, &png_map).ok()
        });
        let cube_count = preview.as_ref().map(|m| m.cube_count).unwrap_or(0);
        return Ok(InspectedCustomModel {
            engine: CustomModelEngine::Figura,
            display_name,
            cube_count,
            preview,
        });
    }

    if has_ysm_json || !geo_entries.is_empty() || allow_opaque_ysm {
        let preferred_geo = pick_primary_geo_entry(&geo_entries);
        let preview = preferred_geo.and_then(|entry_name| {
            let mut raw = String::new();
            archive
                .by_name(&entry_name)
                .ok()?
                .take(16 * 1024 * 1024)
                .read_to_string(&mut raw)
                .ok()?;
            parse_bedrock_geo_json(&raw, fallback_name, &png_map).ok()
        });
        let cube_count = preview.as_ref().map(|m| m.cube_count).unwrap_or(0);
        let display_name = preview
            .as_ref()
            .map(|m| m.display_name.clone())
            .unwrap_or_else(|| fallback_name.to_string());
        return Ok(InspectedCustomModel {
            engine: CustomModelEngine::Ysm,
            display_name,
            cube_count,
            preview,
        });
    }

    Err(
        "Gói .zip không chứa avatar Figura (avatar.json / .bbmodel), model YSM (ysm.json / .geo.json) hay tệp .cpmmodel hợp lệ."
            .into(),
    )
}

fn read_figura_avatar_name<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
) -> Option<String> {
    for i in 0..archive.len() {
        let entry = archive.by_index(i).ok()?;
        let lower = entry.name().ok()?.to_ascii_lowercase();
        let file_name = Path::new(&lower)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if file_name == "avatar.json" {
            let mut raw = String::new();
            entry.take(256 * 1024).read_to_string(&mut raw).ok()?;
            let val: Value = serde_json::from_str(&raw).ok()?;
            let name = val.get("name")?.as_str()?.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn pick_primary_geo_entry(entries: &[String]) -> Option<String> {
    entries
        .iter()
        .find(|e| {
            let l = e.to_ascii_lowercase();
            l.ends_with("main.geo.json") || l.ends_with("/main.json") || l == "main.json"
        })
        .or_else(|| {
            entries
                .iter()
                .find(|e| !e.to_ascii_lowercase().contains("arm"))
        })
        .or_else(|| entries.first())
        .cloned()
}

fn decode_capped_model_png(bytes: &[u8]) -> Option<RgbaImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let mut img = reader.decode().ok()?;
    if img.width() == 0 || img.height() == 0 {
        return None;
    }
    if img.width() > 1024 || img.height() > 1024 {
        img = img.resize(1024, 1024, image::imageops::FilterType::Triangle);
    }
    Some(img.into_rgba8())
}

fn load_zip_pngs<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    png_entries: &[String],
) -> HashMap<String, RgbaImage> {
    let mut map = HashMap::new();
    for name in png_entries.iter().take(16) {
        let Ok(entry) = archive.by_name(name) else {
            continue;
        };
        let mut bytes = Vec::new();
        if entry
            .take(16 * 1024 * 1024)
            .read_to_end(&mut bytes)
            .is_err()
        {
            continue;
        }
        if let Some(rgba) = decode_capped_model_png(&bytes) {
            let lower = name.to_ascii_lowercase();
            let base = Path::new(name)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(name)
                .to_ascii_lowercase();
            if base == lower {
                map.insert(lower, rgba);
            } else {
                map.insert(lower, rgba.clone());
                map.entry(base).or_insert(rgba);
            }
        }
    }
    map
}

fn load_sibling_pngs(path: &Path) -> HashMap<String, RgbaImage> {
    let mut map = HashMap::new();
    let Some(parent) = path.parent() else {
        return map;
    };
    let Ok(entries) = fs::read_dir(parent) else {
        return map;
    };
    for ent in entries.flatten().take(512) {
        if map.len() >= 16 {
            break;
        }
        let p = ent.path();
        let is_png = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.eq_ignore_ascii_case("png"))
            .unwrap_or(false);
        if !is_png {
            continue;
        }
        let Ok(meta) = fs::metadata(&p) else {
            continue;
        };
        if meta.len() > 16 * 1024 * 1024 {
            continue;
        }
        if let Ok(bytes) = fs::read(&p) {
            if let Some(rgba) = decode_capped_model_png(&bytes) {
                if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                    map.insert(fname.to_ascii_lowercase(), rgba);
                }
            }
        }
    }
    map
}

pub fn parse_bbmodel_json(
    raw: &str,
    fallback_name: &str,
    external_pngs: &HashMap<String, RgbaImage>,
) -> Result<CustomModelMeshData, String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("JSON .bbmodel không hợp lệ: {e}"))?;

    let display_name = root
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_name)
        .to_string();

    let res_w = root
        .get("resolution")
        .and_then(|r| r.get("width"))
        .and_then(Value::as_f64)
        .map(|v| v as f32)
        .filter(|v| v.is_finite() && *v >= 1.0)
        .unwrap_or(64.0);
    let res_h = root
        .get("resolution")
        .and_then(|r| r.get("height"))
        .and_then(Value::as_f64)
        .map(|v| v as f32)
        .filter(|v| v.is_finite() && *v >= 1.0)
        .unwrap_or(64.0);

    let (texture, tex_uv_w, tex_uv_h) = extract_bbmodel_texture(&root, external_pngs, res_w, res_h);
    let box_uv_global = root
        .get("meta")
        .and_then(|m| m.get("box_uv"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let mut outliner_map: HashMap<String, (Mat4, bool)> = HashMap::new();
    if let Some(outliner) = root.get("outliner").and_then(Value::as_array) {
        collect_bbmodel_outliner(outliner, Mat4::IDENTITY, true, &mut outliner_map, 0);
    }

    let elements = root
        .get("elements")
        .and_then(Value::as_array)
        .ok_or_else(|| "Tệp .bbmodel không có danh sách khối (elements).".to_string())?;

    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut cube_count = 0usize;

    for elem in elements {
        if cube_count >= MAX_CUSTOM_MODEL_CUBES {
            break;
        }
        if let Some(kind) = elem.get("type").and_then(Value::as_str) {
            if !kind.eq_ignore_ascii_case("cube") {
                continue;
            }
        }
        if elem.get("visibility").and_then(Value::as_bool) == Some(false) {
            continue;
        }

        let Some(from) = parse_vec3(elem.get("from")) else {
            continue;
        };
        let Some(to) = parse_vec3(elem.get("to")) else {
            continue;
        };

        let uuid = elem.get("uuid").and_then(Value::as_str).unwrap_or("");
        let (group_xf, group_vis) = outliner_map
            .get(uuid)
            .copied()
            .unwrap_or((Mat4::IDENTITY, true));
        if !group_vis {
            continue;
        }

        let origin = parse_vec3(elem.get("origin")).unwrap_or(Vec3::ZERO);
        let rot = parse_vec3(elem.get("rotation")).unwrap_or(Vec3::ZERO);
        let cube_xf = group_xf * pivot_euler_zyx(origin, rot);
        let inflate = elem.get("inflate").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let mirror_u = elem
            .get("mirror_uv")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let elem_box_uv = elem
            .get("box_uv")
            .and_then(Value::as_bool)
            .unwrap_or(box_uv_global);

        let min =
            Vec3::new(from.x.min(to.x), from.y.min(to.y), from.z.min(to.z)) - Vec3::splat(inflate);
        let max =
            Vec3::new(from.x.max(to.x), from.y.max(to.y), from.z.max(to.z)) + Vec3::splat(inflate);

        let size = (to - from).abs();
        let uv_offset = parse_vec2(elem.get("uv_offset"));
        let faces_obj = elem.get("faces").and_then(Value::as_object);

        if let (false, Some(faces)) = (elem_box_uv, faces_obj) {
            if append_per_face_bb_cube(
                &mut vertices,
                &mut indices,
                cube_xf,
                min,
                max,
                faces,
                (tex_uv_w, tex_uv_h),
            ) {
                cube_count += 1;
            }
        } else if let Some(uv0) = uv_offset {
            append_box_uv_cube(
                &mut vertices,
                &mut indices,
                cube_xf,
                min,
                max,
                uv0,
                size,
                (tex_uv_w, tex_uv_h),
                mirror_u,
            );
            cube_count += 1;
        } else if let Some(faces) = faces_obj {
            if append_per_face_bb_cube(
                &mut vertices,
                &mut indices,
                cube_xf,
                min,
                max,
                faces,
                (tex_uv_w, tex_uv_h),
            ) {
                cube_count += 1;
            }
        } else {
            append_box_uv_cube(
                &mut vertices,
                &mut indices,
                cube_xf,
                min,
                max,
                Vec2::ZERO,
                size,
                (tex_uv_w, tex_uv_h),
                mirror_u,
            );
            cube_count += 1;
        }
    }

    if vertices.is_empty() || indices.is_empty() {
        return Err("Tệp .bbmodel không có khối hình học hiển thị nào.".into());
    }

    normalize_model_vertices_for_viewport(&mut vertices);

    Ok(CustomModelMeshData {
        vertices,
        indices,
        texture,
        display_name,
        cube_count,
    })
}

pub fn parse_bedrock_geo_json(
    raw: &str,
    fallback_name: &str,
    external_pngs: &HashMap<String, RgbaImage>,
) -> Result<CustomModelMeshData, String> {
    let root: Value = serde_json::from_str(raw)
        .map_err(|e| format!("JSON Bedrock .geo.json không hợp lệ: {e}"))?;

    let (display_name, tex_w, tex_h, bones_val) =
        if let Some(arr) = root.get("minecraft:geometry").and_then(Value::as_array) {
            let geom = arr.first().ok_or_else(|| {
                "Tệp .geo.json không có đối tượng minecraft:geometry.".to_string()
            })?;
            let desc = geom.get("description");
            let id = desc
                .and_then(|d| d.get("identifier"))
                .and_then(Value::as_str)
                .map(|s| s.strip_prefix("geometry.").unwrap_or(s).trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| fallback_name.to_string());
            let tw = desc
                .and_then(|d| d.get("texture_width"))
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .filter(|v| *v >= 1.0)
                .unwrap_or(64.0);
            let th = desc
                .and_then(|d| d.get("texture_height"))
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .filter(|v| *v >= 1.0)
                .unwrap_or(64.0);
            let bones = geom
                .get("bones")
                .and_then(Value::as_array)
                .ok_or_else(|| "Tệp .geo.json không có danh sách xương (bones).".to_string())?;
            (id, tw, th, bones)
        } else {
            let obj = root
                .as_object()
                .ok_or_else(|| "Tệp .geo.json không phải JSON object.".to_string())?;
            let (k, geom) = obj
                .iter()
                .find(|(k, v)| k.starts_with("geometry.") && v.is_object())
                .ok_or_else(|| "Không tìm thấy khối geometry.* trong tệp .geo.json.".to_string())?;
            let id = k
                .strip_prefix("geometry.")
                .unwrap_or(fallback_name)
                .to_string();
            let tw = geom
                .get("texturewidth")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .filter(|v| *v >= 1.0)
                .unwrap_or(64.0);
            let th = geom
                .get("textureheight")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .filter(|v| *v >= 1.0)
                .unwrap_or(64.0);
            let bones = geom
                .get("bones")
                .and_then(Value::as_array)
                .ok_or_else(|| "Tệp .geo.json không có danh sách bones.".to_string())?;
            (id, tw, th, bones)
        };

    struct BoneDef<'a> {
        parent: Option<String>,
        local_xf: Mat4,
        mirror_default: bool,
        cubes: Option<&'a Vec<Value>>,
    }

    let mut bone_defs: HashMap<String, BoneDef<'_>> = HashMap::new();
    let mut bone_order: Vec<String> = Vec::with_capacity(bones_val.len());

    for bone in bones_val {
        let Some(name) = bone.get("name").and_then(Value::as_str) else {
            continue;
        };
        let parent = bone
            .get("parent")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let pivot = parse_vec3(bone.get("pivot")).unwrap_or(Vec3::ZERO);
        let rot = parse_vec3(bone.get("rotation")).unwrap_or(Vec3::ZERO);
        let local_xf = pivot_euler_zyx(pivot, Vec3::new(-rot.x, -rot.y, rot.z));
        let mirror_default = bone.get("mirror").and_then(Value::as_bool).unwrap_or(false);
        let cubes = bone.get("cubes").and_then(Value::as_array);
        bone_defs.insert(
            name.to_string(),
            BoneDef {
                parent,
                local_xf,
                mirror_default,
                cubes,
            },
        );
        bone_order.push(name.to_string());
    }

    let mut resolved_xfs: HashMap<String, Mat4> = HashMap::new();
    for name in &bone_order {
        let mut chain = Vec::new();
        let mut cur = Some(name.clone());
        let mut depth = 0usize;
        while let Some(curr_name) = cur {
            if depth > 64 {
                break;
            }
            depth += 1;
            if let Some(def) = bone_defs.get(&curr_name) {
                chain.push(def.local_xf);
                cur = def.parent.clone();
            } else {
                break;
            }
        }
        let mut world = Mat4::IDENTITY;
        for xf in chain.into_iter().rev() {
            world *= xf;
        }
        resolved_xfs.insert(name.clone(), world);
    }

    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut cube_count = 0usize;

    for name in &bone_order {
        if cube_count >= MAX_CUSTOM_MODEL_CUBES {
            break;
        }
        let Some(def) = bone_defs.get(name) else {
            continue;
        };
        let Some(cubes) = def.cubes else {
            continue;
        };
        let bone_xf = resolved_xfs.get(name).copied().unwrap_or(Mat4::IDENTITY);

        for cube in cubes {
            if cube_count >= MAX_CUSTOM_MODEL_CUBES {
                break;
            }
            let Some(origin) = parse_vec3(cube.get("origin")) else {
                continue;
            };
            let Some(size) = parse_vec3(cube.get("size")) else {
                continue;
            };
            let inflate = cube
                .get("inflate")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .filter(|v| v.is_finite())
                .unwrap_or(0.0);
            let mirror = cube
                .get("mirror")
                .and_then(Value::as_bool)
                .unwrap_or(def.mirror_default);
            let cube_pivot = parse_vec3(cube.get("pivot")).unwrap_or(Vec3::ZERO);
            let cube_rot = parse_vec3(cube.get("rotation")).unwrap_or(Vec3::ZERO);
            let cube_xf = bone_xf
                * pivot_euler_zyx(cube_pivot, Vec3::new(-cube_rot.x, -cube_rot.y, cube_rot.z));

            let min = origin - Vec3::splat(inflate);
            let max = origin + size + Vec3::splat(inflate);

            if let Some(uv_arr) = parse_vec2(cube.get("uv")) {
                append_box_uv_cube(
                    &mut vertices,
                    &mut indices,
                    cube_xf,
                    min,
                    max,
                    uv_arr,
                    size.abs(),
                    (tex_w, tex_h),
                    mirror,
                );
                cube_count += 1;
            } else if let Some(uv_obj) = cube.get("uv").and_then(Value::as_object) {
                if append_per_face_bedrock_cube(
                    &mut vertices,
                    &mut indices,
                    cube_xf,
                    min,
                    max,
                    uv_obj,
                    (tex_w, tex_h),
                ) {
                    cube_count += 1;
                }
            } else {
                append_box_uv_cube(
                    &mut vertices,
                    &mut indices,
                    cube_xf,
                    min,
                    max,
                    Vec2::ZERO,
                    size.abs(),
                    (tex_w, tex_h),
                    mirror,
                );
                cube_count += 1;
            }
        }
    }

    if vertices.is_empty() || indices.is_empty() {
        return Err("Tệp .geo.json không có khối hình học hiển thị nào.".into());
    }

    normalize_model_vertices_for_viewport(&mut vertices);

    let texture =
        pick_best_external_texture(external_pngs).unwrap_or_else(generate_neutral_fallback_texture);

    Ok(CustomModelMeshData {
        vertices,
        indices,
        texture,
        display_name,
        cube_count,
    })
}

fn collect_bbmodel_outliner(
    items: &[Value],
    parent_xf: Mat4,
    parent_visible: bool,
    out: &mut HashMap<String, (Mat4, bool)>,
    depth: usize,
) {
    if depth > 64 {
        return;
    }
    for item in items {
        if let Some(uuid) = item.as_str() {
            out.insert(uuid.to_string(), (parent_xf, parent_visible));
        } else if let Some(obj) = item.as_object() {
            let visible = parent_visible
                && obj
                    .get("visibility")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
            let origin = parse_vec3(obj.get("origin")).unwrap_or(Vec3::ZERO);
            let rot = parse_vec3(obj.get("rotation")).unwrap_or(Vec3::ZERO);
            let xf = parent_xf * pivot_euler_zyx(origin, rot);
            if let Some(children) = obj.get("children").and_then(Value::as_array) {
                collect_bbmodel_outliner(children, xf, visible, out, depth + 1);
            }
        }
    }
}

fn pivot_euler_zyx(pivot: Vec3, rot_deg: Vec3) -> Mat4 {
    if rot_deg.length_squared() <= 1e-8 {
        return Mat4::IDENTITY;
    }
    let rx = rot_deg.x.to_radians();
    let ry = rot_deg.y.to_radians();
    let rz = rot_deg.z.to_radians();
    Mat4::from_translation(pivot)
        * Mat4::from_rotation_z(rz)
        * Mat4::from_rotation_y(ry)
        * Mat4::from_rotation_x(rx)
        * Mat4::from_translation(-pivot)
}

fn extract_bbmodel_texture(
    root: &Value,
    external_pngs: &HashMap<String, RgbaImage>,
    default_w: f32,
    default_h: f32,
) -> (RgbaImage, f32, f32) {
    if let Some(textures) = root.get("textures").and_then(Value::as_array) {
        for tex in textures {
            let uv_w = tex
                .get("uv_width")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .filter(|v| *v >= 1.0)
                .unwrap_or(default_w);
            let uv_h = tex
                .get("uv_height")
                .and_then(Value::as_f64)
                .map(|v| v as f32)
                .filter(|v| *v >= 1.0)
                .unwrap_or(default_h);

            if let Some(src) = tex.get("source").and_then(Value::as_str) {
                if let Some(img) = decode_data_uri_image(src) {
                    return (img, uv_w, uv_h);
                }
            }
            if let Some(name) = tex.get("name").and_then(Value::as_str) {
                let key = name.to_ascii_lowercase();
                if let Some(img) = external_pngs.get(&key) {
                    return (img.clone(), uv_w, uv_h);
                }
                let with_png = if key.ends_with(".png") {
                    key
                } else {
                    format!("{key}.png")
                };
                if let Some(img) = external_pngs.get(&with_png) {
                    return (img.clone(), uv_w, uv_h);
                }
            }
        }
    }

    if let Some(img) = pick_best_external_texture(external_pngs) {
        return (img, default_w, default_h);
    }

    (generate_neutral_fallback_texture(), default_w, default_h)
}

fn pick_best_external_texture(external_pngs: &HashMap<String, RgbaImage>) -> Option<RgbaImage> {
    for preferred in [
        "main.png",
        "texture.png",
        "skin.png",
        "model.png",
        "default.png",
    ] {
        if let Some(img) = external_pngs.get(preferred) {
            return Some(img.clone());
        }
    }
    external_pngs
        .iter()
        .find(|(k, _)| !k.contains("icon") && !k.contains("preview") && !k.contains("arm"))
        .or_else(|| external_pngs.iter().next())
        .map(|(_, v)| v.clone())
}

fn decode_data_uri_image(src: &str) -> Option<RgbaImage> {
    const MAX_DATA_URI_B64_BYTES: usize = 24 * 1024 * 1024;
    let trimmed = src.trim();
    if trimmed.is_empty() {
        return None;
    }
    let payload = trimmed
        .split_once("base64,")
        .map(|(_, b64)| b64)
        .unwrap_or(trimmed);
    if payload.len() > MAX_DATA_URI_B64_BYTES {
        return None;
    }
    let cleaned: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(cleaned.as_bytes())
        .ok()?;
    decode_capped_model_png(&bytes)
}

fn generate_neutral_fallback_texture() -> RgbaImage {
    let mut img = RgbaImage::from_pixel(64, 64, Rgba([186, 198, 212, 255]));
    for y in 0..64 {
        for x in 0..64 {
            if ((x / 8) + (y / 8)) % 2 == 0 {
                img.put_pixel(x, y, Rgba([206, 216, 228, 255]));
            }
        }
    }
    img
}

fn parse_vec3(v: Option<&Value>) -> Option<Vec3> {
    let arr = v?.as_array()?;
    if arr.len() < 3 {
        return None;
    }
    let x = arr[0].as_f64()? as f32;
    let y = arr[1].as_f64()? as f32;
    let z = arr[2].as_f64()? as f32;
    if x.is_finite() && y.is_finite() && z.is_finite() {
        Some(Vec3::new(x, y, z))
    } else {
        None
    }
}

fn parse_vec2(v: Option<&Value>) -> Option<Vec2> {
    let arr = v?.as_array()?;
    if arr.len() < 2 {
        return None;
    }
    let x = arr[0].as_f64()? as f32;
    let y = arr[1].as_f64()? as f32;
    if x.is_finite() && y.is_finite() {
        Some(Vec2::new(x, y))
    } else {
        None
    }
}

fn parse_uv4(v: Option<&Value>) -> Option<[f32; 4]> {
    let arr = v?.as_array()?;
    if arr.len() < 4 {
        return None;
    }
    let a = arr[0].as_f64()? as f32;
    let b = arr[1].as_f64()? as f32;
    let c = arr[2].as_f64()? as f32;
    let d = arr[3].as_f64()? as f32;
    if [a, b, c, d].iter().all(|f| f.is_finite()) {
        Some([a, b, c, d])
    } else {
        None
    }
}

fn face_corners(min: Vec3, max: Vec3, face: &str) -> ([Vec3; 4], Vec3) {
    match face {
        // Blockbench/Bedrock North (-Z)
        "north" => (
            [
                Vec3::new(max.x, max.y, min.z),
                Vec3::new(min.x, max.y, min.z),
                Vec3::new(min.x, min.y, min.z),
                Vec3::new(max.x, min.y, min.z),
            ],
            Vec3::NEG_Z,
        ),
        // South (+Z)
        "south" => (
            [
                Vec3::new(min.x, max.y, max.z),
                Vec3::new(max.x, max.y, max.z),
                Vec3::new(max.x, min.y, max.z),
                Vec3::new(min.x, min.y, max.z),
            ],
            Vec3::Z,
        ),
        // East (+X)
        "east" => (
            [
                Vec3::new(max.x, max.y, max.z),
                Vec3::new(max.x, max.y, min.z),
                Vec3::new(max.x, min.y, min.z),
                Vec3::new(max.x, min.y, max.z),
            ],
            Vec3::X,
        ),
        // West (-X)
        "west" => (
            [
                Vec3::new(min.x, max.y, min.z),
                Vec3::new(min.x, max.y, max.z),
                Vec3::new(min.x, min.y, max.z),
                Vec3::new(min.x, min.y, min.z),
            ],
            Vec3::NEG_X,
        ),
        // Up (+Y)
        "up" => (
            [
                Vec3::new(min.x, max.y, min.z),
                Vec3::new(max.x, max.y, min.z),
                Vec3::new(max.x, max.y, max.z),
                Vec3::new(min.x, max.y, max.z),
            ],
            Vec3::Y,
        ),
        // Down (-Y)
        _ => (
            [
                Vec3::new(min.x, min.y, max.z),
                Vec3::new(max.x, min.y, max.z),
                Vec3::new(max.x, min.y, min.z),
                Vec3::new(min.x, min.y, min.z),
            ],
            Vec3::NEG_Y,
        ),
    }
}

fn append_per_face_bb_cube(
    vertices: &mut Vec<SkinVertex>,
    indices: &mut Vec<u32>,
    transform: Mat4,
    min: Vec3,
    max: Vec3,
    faces: &serde_json::Map<String, Value>,
    tex_size: (f32, f32),
) -> bool {
    let (tw, th) = (tex_size.0.max(1.0), tex_size.1.max(1.0));
    let mut pushed_any = false;
    for face_name in ["north", "south", "east", "west", "up", "down"] {
        let Some(face_val) = faces.get(face_name) else {
            continue;
        };
        if face_val.get("texture").map(Value::is_null).unwrap_or(false) {
            continue;
        }
        let Some([u0, v0, u1, v1]) = parse_uv4(face_val.get("uv")) else {
            continue;
        };
        let rot = face_val
            .get("rotation")
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as i32;
        let (corners, normal) = face_corners(min, max, face_name);
        let uvs = rotated_uv_quad(
            [
                Vec2::new(u0 / tw, v0 / th),
                Vec2::new(u1 / tw, v0 / th),
                Vec2::new(u1 / tw, v1 / th),
                Vec2::new(u0 / tw, v1 / th),
            ],
            rot,
        );
        push_quad_uvs(vertices, indices, transform, corners, normal, uvs);
        pushed_any = true;
    }
    pushed_any
}

fn append_per_face_bedrock_cube(
    vertices: &mut Vec<SkinVertex>,
    indices: &mut Vec<u32>,
    transform: Mat4,
    min: Vec3,
    max: Vec3,
    faces: &serde_json::Map<String, Value>,
    tex_size: (f32, f32),
) -> bool {
    let (tw, th) = (tex_size.0.max(1.0), tex_size.1.max(1.0));
    let mut pushed_any = false;
    for face_name in ["north", "south", "east", "west", "up", "down"] {
        let Some(face_val) = faces.get(face_name) else {
            continue;
        };
        let Some(uv0) = parse_vec2(face_val.get("uv")) else {
            continue;
        };
        let uv_size = parse_vec2(face_val.get("uv_size")).unwrap_or(Vec2::ONE);
        let u0 = uv0.x / tw;
        let v0 = uv0.y / th;
        let u1 = (uv0.x + uv_size.x) / tw;
        let v1 = (uv0.y + uv_size.y) / th;
        let (corners, normal) = face_corners(min, max, face_name);
        let uvs = [
            Vec2::new(u0, v0),
            Vec2::new(u1, v0),
            Vec2::new(u1, v1),
            Vec2::new(u0, v1),
        ];
        push_quad_uvs(vertices, indices, transform, corners, normal, uvs);
        pushed_any = true;
    }
    pushed_any
}

#[allow(clippy::too_many_arguments)]
fn append_box_uv_cube(
    vertices: &mut Vec<SkinVertex>,
    indices: &mut Vec<u32>,
    transform: Mat4,
    min: Vec3,
    max: Vec3,
    uv_origin: Vec2,
    size: Vec3,
    tex_size: (f32, f32),
    mirror_u: bool,
) {
    let dx = size.x.floor().max(0.0);
    let dy = size.y.floor().max(0.0);
    let dz = size.z.floor().max(0.0);
    let u0 = uv_origin.x;
    let v0 = uv_origin.y;
    let (tw, th) = (tex_size.0.max(1.0), tex_size.1.max(1.0));

    let rect = |a_u: f32, a_v: f32, b_u: f32, b_v: f32| -> [Vec2; 4] {
        let (u_l, u_r) = if mirror_u {
            (b_u / tw, a_u / tw)
        } else {
            (a_u / tw, b_u / tw)
        };
        let v_t = a_v / th;
        let v_b = b_v / th;
        [
            Vec2::new(u_l, v_t),
            Vec2::new(u_r, v_t),
            Vec2::new(u_r, v_b),
            Vec2::new(u_l, v_b),
        ]
    };

    let (north_c, north_n) = face_corners(min, max, "north");
    push_quad_uvs(
        vertices,
        indices,
        transform,
        north_c,
        north_n,
        rect(u0 + dz, v0 + dz, u0 + dz + dx, v0 + dz + dy),
    );

    let (south_c, south_n) = face_corners(min, max, "south");
    push_quad_uvs(
        vertices,
        indices,
        transform,
        south_c,
        south_n,
        rect(
            u0 + 2.0 * dz + dx,
            v0 + dz,
            u0 + 2.0 * dz + 2.0 * dx,
            v0 + dz + dy,
        ),
    );

    let (east_c, east_n) = face_corners(min, max, "east");
    let east_uv = if mirror_u {
        rect(u0 + dz + dx, v0 + dz, u0 + 2.0 * dz + dx, v0 + dz + dy)
    } else {
        rect(u0, v0 + dz, u0 + dz, v0 + dz + dy)
    };
    push_quad_uvs(vertices, indices, transform, east_c, east_n, east_uv);

    let (west_c, west_n) = face_corners(min, max, "west");
    let west_uv = if mirror_u {
        rect(u0, v0 + dz, u0 + dz, v0 + dz + dy)
    } else {
        rect(u0 + dz + dx, v0 + dz, u0 + 2.0 * dz + dx, v0 + dz + dy)
    };
    push_quad_uvs(vertices, indices, transform, west_c, west_n, west_uv);

    let (up_c, up_n) = face_corners(min, max, "up");
    push_quad_uvs(
        vertices,
        indices,
        transform,
        up_c,
        up_n,
        rect(u0 + dz, v0, u0 + dz + dx, v0 + dz),
    );

    let (down_c, down_n) = face_corners(min, max, "down");
    push_quad_uvs(
        vertices,
        indices,
        transform,
        down_c,
        down_n,
        rect(u0 + dz + dx, v0 + dz, u0 + dz + 2.0 * dx, v0),
    );
}

fn rotated_uv_quad(uvs: [Vec2; 4], rot_deg: i32) -> [Vec2; 4] {
    let steps = (rot_deg.rem_euclid(360) / 90) as usize;
    match steps {
        1 => [uvs[3], uvs[0], uvs[1], uvs[2]],
        2 => [uvs[2], uvs[3], uvs[0], uvs[1]],
        3 => [uvs[1], uvs[2], uvs[3], uvs[0]],
        _ => uvs,
    }
}

fn push_quad_uvs(
    vertices: &mut Vec<SkinVertex>,
    indices: &mut Vec<u32>,
    transform: Mat4,
    corners: [Vec3; 4],
    local_normal: Vec3,
    uvs: [Vec2; 4],
) {
    let base = vertices.len() as u32;
    let world_n = transform
        .transform_vector3(local_normal)
        .normalize_or_zero();
    let normal = if world_n.length_squared() > 1e-6 {
        world_n
    } else {
        Vec3::Y
    };
    let mut pts = [Vec3::ZERO; 4];
    for i in 0..4 {
        let p = transform.transform_point3(corners[i]);
        if !p.is_finite() || !uvs[i].is_finite() {
            return;
        }
        pts[i] = p;
    }
    for i in 0..4 {
        vertices.push(SkinVertex {
            position: [pts[i].x, pts[i].y, pts[i].z],
            normal: [normal.x, normal.y, normal.z],
            uv: [uvs[i].x, uvs[i].y],
        });
    }
    indices.extend_from_slice(&[base, base + 3, base + 2, base, base + 2, base + 1]);
}

fn normalize_model_vertices_for_viewport(vertices: &mut [SkinVertex]) {
    if vertices.is_empty() {
        return;
    }
    // Rotate 180° around Y so North (-Z in Blockbench/Bedrock) faces +Z (viewport camera)
    for v in vertices.iter_mut() {
        v.position[0] = -v.position[0];
        v.position[2] = -v.position[2];
        v.normal[0] = -v.normal[0];
        v.normal[2] = -v.normal[2];
    }

    let mut min_v = [f64::INFINITY; 3];
    let mut max_v = [f64::NEG_INFINITY; 3];
    for v in vertices.iter() {
        if !v.position[0].is_finite() || !v.position[1].is_finite() || !v.position[2].is_finite() {
            continue;
        }
        for k in 0..3 {
            let p = f64::from(v.position[k]);
            min_v[k] = min_v[k].min(p);
            max_v[k] = max_v[k].max(p);
        }
    }
    if !min_v[0].is_finite() || !max_v[0].is_finite() {
        return;
    }

    let center_x = (min_v[0] + max_v[0]) * 0.5;
    let center_z = (min_v[2] + max_v[2]) * 0.5;
    let height = (max_v[1] - min_v[1]).max(0.01);
    let max_horiz = (max_v[0] - min_v[0]).max(max_v[2] - min_v[2]).max(0.01);
    let scale = if !(12.0..=38.0).contains(&height) || max_horiz > 44.0 {
        (30.0 / height).min(36.0 / max_horiz)
    } else {
        1.0
    };
    if !scale.is_finite() || scale <= 0.0 {
        return;
    }

    for v in vertices.iter_mut() {
        let x = (f64::from(v.position[0]) - center_x) * scale;
        let y = (f64::from(v.position[1]) - min_v[1]) * scale;
        let z = (f64::from(v.position[2]) - center_z) * scale;
        if x.is_finite() && y.is_finite() && z.is_finite() {
            v.position = [x as f32, y as f32, z as f32];
        } else {
            v.position = [0.0, 0.0, 0.0];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use uuid::Uuid;

    fn sample_png_base64() -> String {
        let mut img = RgbaImage::from_pixel(16, 16, Rgba([40, 200, 120, 255]));
        img.put_pixel(4, 4, Rgba([240, 90, 50, 255]));
        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(
                &mut std::io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&png_bytes)
        )
    }

    #[test]
    fn parses_bbmodel_with_embedded_texture_and_outliner_groups() {
        let b64 = sample_png_base64();
        let bb = serde_json::json!({
            "name": "CyberKnight",
            "resolution": { "width": 64, "height": 64 },
            "elements": [
                {
                    "uuid": "head-cube",
                    "from": [-4, 24, -4],
                    "to": [4, 32, 4],
                    "origin": [0, 24, 0],
                    "rotation": [0, 15, 0],
                    "faces": {
                        "north": { "uv": [0, 0, 8, 8], "texture": 0 },
                        "south": { "uv": [8, 0, 16, 8], "texture": 0 },
                        "east": { "uv": [0, 8, 8, 16], "texture": 0 },
                        "west": { "uv": [8, 8, 16, 16], "texture": 0 },
                        "up": { "uv": [0, 0, 8, 8], "texture": 0 },
                        "down": { "uv": [0, 0, 8, 8], "texture": 0 }
                    }
                },
                {
                    "uuid": "body-cube",
                    "from": [-4, 0, -2],
                    "to": [4, 24, 2],
                    "uv_offset": [16, 16]
                }
            ],
            "outliner": [
                {
                    "name": "head",
                    "origin": [0, 24, 0],
                    "rotation": [0, 0, 0],
                    "children": ["head-cube"]
                },
                "body-cube"
            ],
            "textures": [
                { "name": "knight.png", "source": b64, "uv_width": 64, "uv_height": 64 }
            ]
        });

        let mesh = parse_bbmodel_json(&bb.to_string(), "fallback", &HashMap::new()).unwrap();
        assert_eq!(mesh.display_name, "CyberKnight");
        assert_eq!(mesh.cube_count, 2);
        assert_eq!(mesh.vertices.len(), 2 * 24);
        assert_eq!(mesh.indices.len(), 2 * 36);
        assert_eq!(mesh.texture.dimensions(), (16, 16));
        assert_eq!(*mesh.texture.get_pixel(4, 4), Rgba([240, 90, 50, 255]));
        let min_y = mesh
            .vertices
            .iter()
            .map(|v| v.position[1])
            .fold(f32::INFINITY, f32::min);
        assert!(min_y.abs() < 1e-4, "model feet must rest on y=0: {min_y}");
    }

    #[test]
    fn parses_bedrock_ysm_zip_and_rejects_zip_slip() {
        let temp = std::env::temp_dir().join(format!("thk-ysm-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&temp).unwrap();

        let ysm_zip = temp.join("anime_hero.zip");
        {
            let f = fs::File::create(&ysm_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("ysm.json", opts).unwrap();
            zw.write_all(br#"{"spec": 2, "properties": {"name": "AnimeHero"}}"#)
                .unwrap();

            let geo = serde_json::json!({
                "format_version": "1.12.0",
                "minecraft:geometry": [{
                    "description": {
                        "identifier": "geometry.anime_hero",
                        "texture_width": 64,
                        "texture_height": 64
                    },
                    "bones": [
                        {
                            "name": "root",
                            "pivot": [0, 0, 0],
                            "cubes": [
                                { "origin": [-4, 0, -2], "size": [8, 28, 4], "uv": [0, 0] }
                            ]
                        }
                    ]
                }]
            });
            zw.start_file("models/main.geo.json", opts).unwrap();
            zw.write_all(geo.to_string().as_bytes()).unwrap();

            let mut png_bytes = Vec::new();
            image::DynamicImage::ImageRgba8(RgbaImage::from_pixel(
                32,
                32,
                Rgba([90, 140, 250, 255]),
            ))
            .write_to(
                &mut std::io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
            zw.start_file("textures/main.png", opts).unwrap();
            zw.write_all(&png_bytes).unwrap();
            zw.finish().unwrap();
        }

        let inspected = inspect_and_load_custom_model(&ysm_zip).unwrap();
        assert_eq!(inspected.engine, CustomModelEngine::Ysm);
        assert_eq!(inspected.cube_count, 1);
        assert!(inspected.preview.is_some());

        // Malicious zip-slip entry must be rejected
        let bad_zip = temp.join("evil.zip");
        {
            let f = fs::File::create(&bad_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("../escape.json", opts).unwrap();
            zw.write_all(b"{}").unwrap();
            zw.finish().unwrap();
        }
        assert!(inspect_and_load_custom_model(&bad_zip).is_err());

        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn validates_cpmmodel_magic_byte_and_extracts_name() {
        let mut valid = vec![0x53u8];
        let name = b"DragonKnight";
        valid.extend_from_slice(&(name.len() as u16).to_be_bytes());
        valid.extend_from_slice(name);
        valid.extend_from_slice(&[0u8; 16]);

        let info = inspect_cpm_bytes(&valid, "fallback").unwrap();
        assert_eq!(info.engine, CustomModelEngine::Cpm);
        assert_eq!(info.display_name, "DragonKnight");
        assert!(info.preview.is_none());

        assert!(inspect_cpm_bytes(&[0x00, 0x01, 0x02, 0x03], "bad").is_err());
    }
}
