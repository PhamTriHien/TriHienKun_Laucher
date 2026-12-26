#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

use crate::game_session::{
    notify_grab_state, notify_jvm_exit, start_game_jvm, stop_game_jvm, update_game_surface,
};
use crate::host_bridge::{
    complete_pick_request, init_host, shutdown_host, stage_picked_fd, sync_host_state,
    sync_network_from_java,
};
use crate::jni_helpers::{
    clear_pending_exception, delete_local_ref, is_env_valid, jobject_array_to_strings,
    jstring_to_string, new_jfloat_array, new_jint_array, new_jni_string, strings_to_jobject_array,
};
use crate::overlay_engine::{
    overlay_configure_viewport, overlay_connect_from_bridge_dir, overlay_copy_render_floats,
    overlay_copy_render_ints, overlay_copy_render_strings, overlay_disconnect_session,
    overlay_on_generic_motion, overlay_on_ime_backspace, overlay_on_ime_commit,
    overlay_on_key_event, overlay_on_tick, overlay_on_touch, overlay_prepare_render_frame,
    overlay_reload_controls, overlay_set_ime_open, overlay_set_window_focus,
};
use crate::protocol::{
    read_saved_orientation, resolve_launch_orientation, set_pending_install_apk_atomic,
    take_pending_install_apk_if_fresh, write_apk_install_event_atomic,
    write_clipboard_read_event_atomic, write_focus_mode_atomic, AndroidPermissionSnapshot,
};
use jni_sys::{
    jboolean, jclass, jfloat, jfloatArray, jint, jintArray, jlong, jobject, jobjectArray, jstring,
    JNIEnv,
};
use std::fs::File;
use std::os::unix::io::FromRawFd;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

#[inline]
unsafe fn run_jni_void<F: FnOnce()>(env: *mut JNIEnv, f: F) {
    if !is_env_valid(env) {
        return;
    }
    let _ = clear_pending_exception(env);
    let _ = catch_unwind(AssertUnwindSafe(f));
    let _ = clear_pending_exception(env);
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeInitHost(
    env: *mut JNIEnv,
    _cls: jclass,
    activity: jobject,
    files_dir: jstring,
    apk_source_dir: jstring,
    soc_hint: jstring,
) {
    run_jni_void(env, || {
        let files = jstring_to_string(env, files_dir);
        let apk = jstring_to_string(env, apk_source_dir);
        let soc = jstring_to_string(env, soc_hint);
        init_host(env, activity, files, apk, soc);
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeShutdownHost(
    env: *mut JNIEnv,
    _cls: jclass,
) {
    run_jni_void(env, || {
        shutdown_host(env);
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeSyncHostState(
    env: *mut JNIEnv,
    _cls: jclass,
    ignore_battery: jboolean,
    can_overlay: jboolean,
    notif_enabled: jboolean,
    keep_alive: jboolean,
    overlay_showing: jboolean,
    surface_ready: jboolean,
    surface_w: jint,
    surface_h: jint,
    game_running: jboolean,
    inset_l: jint,
    inset_t: jint,
    inset_r: jint,
    inset_b: jint,
) {
    run_jni_void(env, || {
        sync_host_state(AndroidPermissionSnapshot {
            ignore_battery_optimizations: ignore_battery,
            can_draw_overlays: can_overlay,
            notifications_enabled: notif_enabled,
            keep_alive_running: keep_alive,
            overlay_showing,
            surface_ready,
            surface_width: surface_w.max(0) as u32,
            surface_height: surface_h.max(0) as u32,
            game_process_running: game_running,
            safe_inset_left_px: inset_l.max(0) as u32,
            safe_inset_top_px: inset_t.max(0) as u32,
            safe_inset_right_px: inset_r.max(0) as u32,
            safe_inset_bottom_px: inset_b.max(0) as u32,
        });
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeSyncNetworkFromJava(
    env: *mut JNIEnv,
    _cls: jclass,
    iface_pairs: jobjectArray,
    global_ipv6: jobjectArray,
    dns_servers: jobjectArray,
) {
    run_jni_void(env, || {
        let pairs = jobject_array_to_strings(env, iface_pairs);
        let ipv6 = jobject_array_to_strings(env, global_ipv6);
        let dns = jobject_array_to_strings(env, dns_servers);
        sync_network_from_java(pairs, ipv6, dns);
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeReadSavedOrientation(
    env: *mut JNIEnv,
    _cls: jclass,
    files_dir: jstring,
) -> jstring {
    if !is_env_valid(env) {
        return std::ptr::null_mut();
    }
    let _ = clear_pending_exception(env);
    let out = catch_unwind(AssertUnwindSafe(|| {
        let dir = jstring_to_string(env, files_dir);
        let saved = read_saved_orientation(Path::new(&dir));
        new_jni_string(env, &saved)
    }))
    .unwrap_or(std::ptr::null_mut());
    let _ = clear_pending_exception(env);
    out
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeResolveLaunchOrientation(
    env: *mut JNIEnv,
    _cls: jclass,
    files_dir: jstring,
    win_w: jint,
    win_h: jint,
) -> jstring {
    if !is_env_valid(env) {
        return std::ptr::null_mut();
    }
    let _ = clear_pending_exception(env);
    let out = catch_unwind(AssertUnwindSafe(|| {
        let dir = jstring_to_string(env, files_dir);
        let saved = read_saved_orientation(Path::new(&dir));
        let resolved = resolve_launch_orientation(&saved, win_w, win_h);
        new_jni_string(env, &resolved)
    }))
    .unwrap_or(std::ptr::null_mut());
    let _ = clear_pending_exception(env);
    out
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeWriteFocusMode(
    env: *mut JNIEnv,
    _cls: jclass,
    files_dir: jstring,
    mode: jstring,
) {
    run_jni_void(env, || {
        let dir = jstring_to_string(env, files_dir);
        let mode_str = jstring_to_string(env, mode);
        if !dir.trim().is_empty() {
            write_focus_mode_atomic(Path::new(dir.trim()), &mode_str);
        }
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeStagePickedFd(
    env: *mut JNIEnv,
    _cls: jclass,
    files_dir: jstring,
    detached_fd: jint,
    display_name: jstring,
) -> jstring {
    if !is_env_valid(env) {
        if detached_fd >= 0 {
            drop(File::from_raw_fd(detached_fd));
        }
        return std::ptr::null_mut();
    }
    let _ = clear_pending_exception(env);
    let out = catch_unwind(AssertUnwindSafe(|| {
        if detached_fd < 0 {
            return new_jni_string(env, "");
        }
        let dir = jstring_to_string(env, files_dir);
        let name = jstring_to_string(env, display_name);
        let staged = stage_picked_fd(Path::new(dir.trim()), detached_fd, &name);
        new_jni_string(env, &staged)
    }))
    .unwrap_or(std::ptr::null_mut());
    let _ = clear_pending_exception(env);
    out
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeCompletePickRequest(
    env: *mut JNIEnv,
    _cls: jclass,
    files_dir: jstring,
    req_id: jstring,
    staged_paths: jobjectArray,
) {
    run_jni_void(env, || {
        let dir = jstring_to_string(env, files_dir);
        let id = jstring_to_string(env, req_id);
        let paths = jobject_array_to_strings(env, staged_paths);
        complete_pick_request(Path::new(dir.trim()), &id, paths);
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeReportApkInstallResult(
    env: *mut JNIEnv,
    _cls: jclass,
    files_dir: jstring,
    status: jstring,
    detail: jstring,
) {
    run_jni_void(env, || {
        let dir = jstring_to_string(env, files_dir);
        let status_str = jstring_to_string(env, status);
        let detail_str = jstring_to_string(env, detail);
        if !dir.trim().is_empty() && !status_str.trim().is_empty() {
            write_apk_install_event_atomic(Path::new(dir.trim()), &status_str, &detail_str);
        }
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeSetPendingInstallApk(
    env: *mut JNIEnv,
    _cls: jclass,
    files_dir: jstring,
    apk_path: jstring,
) {
    run_jni_void(env, || {
        let dir = jstring_to_string(env, files_dir);
        let path_str = jstring_to_string(env, apk_path);
        if !dir.trim().is_empty() {
            set_pending_install_apk_atomic(Path::new(dir.trim()), &path_str);
        }
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeTakePendingInstallApk(
    env: *mut JNIEnv,
    _cls: jclass,
    files_dir: jstring,
) -> jstring {
    if !is_env_valid(env) {
        return std::ptr::null_mut();
    }
    let _ = clear_pending_exception(env);
    let out = catch_unwind(AssertUnwindSafe(|| {
        let dir = jstring_to_string(env, files_dir);
        let value = if dir.trim().is_empty() {
            String::new()
        } else {
            take_pending_install_apk_if_fresh(Path::new(dir.trim()), 600).unwrap_or_default()
        };
        new_jni_string(env, &value)
    }))
    .unwrap_or(std::ptr::null_mut());
    let _ = clear_pending_exception(env);
    out
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeReportClipboardText(
    env: *mut JNIEnv,
    _cls: jclass,
    files_dir: jstring,
    target: jstring,
    request_id: jstring,
    text: jstring,
    focus_unavailable: jboolean,
) {
    run_jni_void(env, || {
        let dir = jstring_to_string(env, files_dir);
        let target_str = jstring_to_string(env, target);
        let req_id_str = jstring_to_string(env, request_id);
        let text_str = jstring_to_string(env, text);
        if !dir.trim().is_empty() && !target_str.trim().is_empty() {
            write_clipboard_read_event_atomic(
                Path::new(dir.trim()),
                &target_str,
                &req_id_str,
                &text_str,
                focus_unavailable,
            );
        }
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeReportKeepAliveStopped(
    env: *mut JNIEnv,
    _cls: jclass,
    files_dir: jstring,
) {
    run_jni_void(env, || {
        let dir = jstring_to_string(env, files_dir);
        if !dir.trim().is_empty() {
            crate::protocol::write_keep_alive_stopped_flag_atomic(Path::new(dir.trim()));
        }
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeStartGameJvm(
    env: *mut JNIEnv,
    _cls: jclass,
    app_context: jobject,
    files_dir: jstring,
    apk_source_dir: jstring,
    spec_path: jstring,
    initial_surface: jobject,
    width: jint,
    height: jint,
    dns_servers: jobjectArray,
) {
    run_jni_void(env, || {
        let files = jstring_to_string(env, files_dir);
        let apk = jstring_to_string(env, apk_source_dir);
        let spec = jstring_to_string(env, spec_path);
        let dns = jobject_array_to_strings(env, dns_servers);
        start_game_jvm(
            env,
            app_context,
            files,
            apk,
            spec,
            initial_surface,
            width,
            height,
            dns,
        );
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeUpdateGameSurface(
    env: *mut JNIEnv,
    _cls: jclass,
    surface: jobject,
    width: jint,
    height: jint,
) {
    run_jni_void(env, || {
        update_game_surface(env, surface, width, height);
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeStopGameJvm(
    env: *mut JNIEnv,
    _cls: jclass,
) {
    run_jni_void(env, || {
        stop_game_jvm(env);
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeNotifyGrabState(
    env: *mut JNIEnv,
    _cls: jclass,
    grabbing: jboolean,
) {
    run_jni_void(env, || {
        notify_grab_state(grabbing);
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeNotifyJvmExit(
    env: *mut JNIEnv,
    _cls: jclass,
    code: jint,
) {
    run_jni_void(env, || {
        notify_jvm_exit(Some(env), code);
    });
}

#[inline]
unsafe fn run_jni_i32<F: FnOnce() -> i32>(env: *mut JNIEnv, f: F) -> jint {
    if !is_env_valid(env) {
        return 0;
    }
    let _ = clear_pending_exception(env);
    let out = catch_unwind(AssertUnwindSafe(f)).unwrap_or(0);
    let _ = clear_pending_exception(env);
    out
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlayConnect(
    env: *mut JNIEnv,
    _cls: jclass,
    files_dir: jstring,
) {
    run_jni_void(env, || {
        let dir = jstring_to_string(env, files_dir);
        if !dir.trim().is_empty() {
            overlay_connect_from_bridge_dir(Path::new(dir.trim()));
        }
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlayDisconnect(
    env: *mut JNIEnv,
    _cls: jclass,
) {
    run_jni_void(env, || {
        overlay_disconnect_session();
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlayReloadControls(
    env: *mut JNIEnv,
    _cls: jclass,
    controls_path: jstring,
) {
    run_jni_void(env, || {
        let path_str = jstring_to_string(env, controls_path);
        let trimmed = path_str.trim();
        if trimmed.is_empty() {
            overlay_reload_controls(None);
        } else {
            overlay_reload_controls(Some(Path::new(trimmed)));
        }
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlayConfigureViewport(
    env: *mut JNIEnv,
    _cls: jclass,
    view_w: jfloat,
    view_h: jfloat,
    density: jfloat,
    safe_l: jfloat,
    safe_t: jfloat,
    safe_r: jfloat,
    safe_b: jfloat,
) {
    run_jni_void(env, || {
        overlay_configure_viewport(view_w, view_h, density, safe_l, safe_t, safe_r, safe_b);
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlayTouch(
    env: *mut JNIEnv,
    _cls: jclass,
    action_masked: jint,
    pointer_id: jint,
    x: jfloat,
    y: jfloat,
    now_ms: jlong,
) -> jint {
    run_jni_i32(env, || {
        overlay_on_touch(action_masked, pointer_id, x, y, now_ms)
    })
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlayTick(
    env: *mut JNIEnv,
    _cls: jclass,
    now_ms: jlong,
) -> jint {
    run_jni_i32(env, || overlay_on_tick(now_ms))
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlayImeCommit(
    env: *mut JNIEnv,
    _cls: jclass,
    text: jstring,
    now_ms: jlong,
) -> jint {
    run_jni_i32(env, || {
        let s = jstring_to_string(env, text);
        overlay_on_ime_commit(&s, now_ms)
    })
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlayImeBackspace(
    env: *mut JNIEnv,
    _cls: jclass,
    count: jint,
    now_ms: jlong,
) -> jint {
    run_jni_i32(env, || overlay_on_ime_backspace(count, now_ms))
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlayKeyEvent(
    env: *mut JNIEnv,
    _cls: jclass,
    android_keycode: jint,
    down: jboolean,
    unicode_char: jint,
    meta_state: jint,
    is_gamepad: jboolean,
    now_ms: jlong,
) -> jint {
    run_jni_i32(env, || {
        overlay_on_key_event(
            android_keycode,
            down,
            unicode_char,
            meta_state,
            is_gamepad,
            now_ms,
        )
    })
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlayGenericMotion(
    env: *mut JNIEnv,
    _cls: jclass,
    action_masked: jint,
    is_mouse: jboolean,
    is_gamepad: jboolean,
    x: jfloat,
    y: jfloat,
    scroll_x: jfloat,
    scroll_y: jfloat,
    ax0: jfloat,
    ax1: jfloat,
    ax2: jfloat,
    ax3: jfloat,
    ax4: jfloat,
    ax5: jfloat,
) -> jint {
    run_jni_i32(env, || {
        overlay_on_generic_motion(
            action_masked,
            is_mouse,
            is_gamepad,
            x,
            y,
            scroll_x,
            scroll_y,
            [ax0, ax1, ax2, ax3, ax4, ax5],
        )
    })
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlaySetWindowFocus(
    env: *mut JNIEnv,
    _cls: jclass,
    focused: jboolean,
) {
    run_jni_void(env, || {
        overlay_set_window_focus(focused);
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlaySetImeOpen(
    env: *mut JNIEnv,
    _cls: jclass,
    open: jboolean,
) {
    run_jni_void(env, || {
        overlay_set_ime_open(open);
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlayPrepareRenderFrame(
    env: *mut JNIEnv,
    _cls: jclass,
) -> jint {
    run_jni_i32(env, overlay_prepare_render_frame)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlayCopyRenderInts(
    env: *mut JNIEnv,
    _cls: jclass,
) -> jintArray {
    if !is_env_valid(env) {
        return std::ptr::null_mut();
    }
    let _ = clear_pending_exception(env);
    let out = catch_unwind(AssertUnwindSafe(|| {
        let data = overlay_copy_render_ints();
        new_jint_array(env, &data)
    }))
    .unwrap_or(std::ptr::null_mut());
    let _ = clear_pending_exception(env);
    out
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlayCopyRenderFloats(
    env: *mut JNIEnv,
    _cls: jclass,
) -> jfloatArray {
    if !is_env_valid(env) {
        return std::ptr::null_mut();
    }
    let _ = clear_pending_exception(env);
    let out = catch_unwind(AssertUnwindSafe(|| {
        let data = overlay_copy_render_floats();
        new_jfloat_array(env, &data)
    }))
    .unwrap_or(std::ptr::null_mut());
    let _ = clear_pending_exception(env);
    out
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_trihienkun_laucher_ThkNativeBridge_nativeOverlayCopyRenderStrings(
    env: *mut JNIEnv,
    _cls: jclass,
) -> jobjectArray {
    if !is_env_valid(env) {
        return std::ptr::null_mut();
    }
    let _ = clear_pending_exception(env);
    let out = catch_unwind(AssertUnwindSafe(|| {
        let items = overlay_copy_render_strings();
        let str_cls = ((**env).v1_6.FindClass)(env, c"java/lang/String".as_ptr());
        if clear_pending_exception(env) || str_cls.is_null() {
            return std::ptr::null_mut();
        }
        let arr = strings_to_jobject_array(env, str_cls, &items);
        delete_local_ref(env, str_cls);
        arr
    }))
    .unwrap_or(std::ptr::null_mut());
    let _ = clear_pending_exception(env);
    out
}
