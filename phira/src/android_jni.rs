//! Gradle loads the Rust cdylib directly, so forward the JVM to miniquad.
use jni::sys::{jint, JavaVM, JNI_VERSION_1_6};
use std::ffi::c_void;

extern "C" {
    fn jni_on_load(vm: *mut c_void);
}

#[no_mangle]
pub unsafe extern "system" fn JNI_OnLoad(vm: *mut JavaVM, _reserved: *mut c_void) -> jint {
    jni_on_load(vm.cast());
    JNI_VERSION_1_6
}
