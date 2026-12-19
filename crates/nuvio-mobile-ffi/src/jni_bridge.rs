//! Android JNI bridge exposing async RPC & event callbacks to Kotlin (`com.nuvio.tv.bridge.NuvioNativeBridge`).

use std::sync::{Arc, Mutex};

use jni::objects::{Global, JObject, JString};
use jni::sys::jlong;
use jni::{jni_sig, jni_str, Env, EnvUnowned, JavaVM};
use serde_json::Value;
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

use crate::service::{MobileCoreState, MobileEventEnvelope};

struct AndroidHost {
    runtime: Runtime,
    core: Arc<MobileCoreState>,
}

static HOST: Mutex<Option<AndroidHost>> = Mutex::new(None);

#[no_mangle]
pub extern "system" fn Java_com_nuvio_tv_bridge_NuvioNativeBridge_nativeInit<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _class: JObject<'local>,
    context: JObject<'local>,
    db_path: JString<'local>,
    cache_dir: JString<'local>,
    downloads_dir: JString<'local>,
    image_cache_max_bytes: jlong,
    callback_obj: JObject<'local>,
) -> JString<'local> {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<JString<'local>> {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let _ = android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("nuvio-rust"),
        );

        let _ = rustls_platform_verifier::android::init_with_env(env, context);

        let db_str: String = db_path.try_to_string(env)?;
        let cache_str: String = cache_dir.try_to_string(env)?;
        let dl_str: String = downloads_dir.try_to_string(env)?;
        let vm: JavaVM = env.get_java_vm()?;
        let global_cb: Global<JObject<'static>> = env.new_global_ref(&callback_obj)?;

        let mut host_guard = HOST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref existing) = *host_guard {
            return env.new_string(existing.core.bridge.base_url());
        }

        let init_res = (|| -> Result<AndroidHost, String> {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .worker_threads(4)
                .build()
                .map_err(|e| format!("failed to create tokio runtime: {e}"))?;

            let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<MobileEventEnvelope>();
            let max_img = (image_cache_max_bytes > 0).then_some(image_cache_max_bytes as i64);
            let core = runtime.block_on(MobileCoreState::initialize(
                db_str, cache_str, dl_str, max_img, ev_tx,
            ))?;

            let vm_clone = vm;
            let cb_ref = Arc::new(global_cb);
            runtime.spawn(async move {
                while let Some(ev) = ev_rx.recv().await {
                    if let Ok(json_str) = serde_json::to_string(&ev.payload) {
                        let _ = dispatch_kotlin_event(&vm_clone, &cb_ref, &ev.event, &json_str);
                    }
                }
            });

            Ok(AndroidHost { runtime, core })
        })();

        match init_res {
            Ok(host) => {
                let base_url = host.core.bridge.base_url();
                *host_guard = Some(host);
                env.new_string(base_url)
            }
            Err(err) => env.new_string(format!("ERR:{err}")),
        }
    });

    outcome.resolve::<jni::errors::LogErrorAndDefault>()
}

#[no_mangle]
pub extern "system" fn Java_com_nuvio_tv_bridge_NuvioNativeBridge_nativeInvokeAsync<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _class: JObject<'local>,
    request_id: JString<'local>,
    command: JString<'local>,
    args_json: JString<'local>,
    callback_obj: JObject<'local>,
) {
    let _ = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        let req_id: String = request_id.try_to_string(env)?;
        let cmd: String = command.try_to_string(env)?;
        let args_str: String = args_json.try_to_string(env)?;
        let vm: JavaVM = env.get_java_vm()?;
        let global_cb: Global<JObject<'static>> = env.new_global_ref(&callback_obj)?;

        let host_guard = HOST.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref host) = *host_guard else {
            drop(host_guard);
            let _ = dispatch_kotlin_rpc_result(
                &vm,
                &global_cb,
                &req_id,
                false,
                "Nuvio native core is not initialized",
            );
            return Ok(());
        };

        let core = Arc::clone(&host.core);
        let handle = host.runtime.handle().clone();
        drop(host_guard);

        handle.spawn(async move {
            let parsed_args: Value = match serde_json::from_str(&args_str) {
                Ok(v) => v,
                Err(e) => {
                    let _ = dispatch_kotlin_rpc_result(
                        &vm,
                        &global_cb,
                        &req_id,
                        false,
                        &format!("Invalid JSON arguments for {cmd}: {e}"),
                    );
                    return;
                }
            };
            match core.dispatch(&cmd, parsed_args).await {
                Ok(val) => {
                    let payload = serde_json::to_string(&val).unwrap_or_else(|_| "null".to_string());
                    let _ = dispatch_kotlin_rpc_result(&vm, &global_cb, &req_id, true, &payload);
                }
                Err(err) => {
                    let _ = dispatch_kotlin_rpc_result(&vm, &global_cb, &req_id, false, &err);
                }
            }
        });
        Ok(())
    }).resolve::<jni::errors::LogErrorAndDefault>();
}

#[no_mangle]
pub extern "system" fn Java_com_nuvio_tv_bridge_NuvioNativeBridge_nativeShutdown<'local>(
    _unowned_env: EnvUnowned<'local>,
    _class: JObject<'local>,
) {
    let taken = {
        let mut host_guard = HOST.lock().unwrap_or_else(|e| e.into_inner());
        host_guard.take()
    };
    if let Some(host) = taken {
        host.runtime.block_on(host.core.shutdown());
        drop(host);
    }
}

fn dispatch_kotlin_rpc_result(
    vm: &JavaVM,
    callback: &Global<JObject<'static>>,
    req_id: &str,
    ok: bool,
    payload: &str,
) -> jni::errors::Result<()> {
    vm.attach_current_thread(|env: &mut Env| -> jni::errors::Result<()> {
        let j_req = env.new_string(req_id)?;
        let j_pay = env.new_string(payload)?;
        env.call_method(
            callback,
            jni_str!("onRpcResult"),
            jni_sig!((id: JString, ok: jboolean, payload: JString) -> ()),
            &[(&j_req).into(), ok.into(), (&j_pay).into()],
        )?;
        Ok(())
    })
}

fn dispatch_kotlin_event(
    vm: &JavaVM,
    callback: &Global<JObject<'static>>,
    event_name: &str,
    payload_json: &str,
) -> jni::errors::Result<()> {
    vm.attach_current_thread(|env: &mut Env| -> jni::errors::Result<()> {
        let j_name = env.new_string(event_name)?;
        let j_pay = env.new_string(payload_json)?;
        env.call_method(
            callback,
            jni_str!("onEvent"),
            jni_sig!((eventName: JString, payloadJson: JString) -> ()),
            &[(&j_name).into(), (&j_pay).into()],
        )?;
        Ok(())
    })
}
