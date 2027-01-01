//go:build android

package main

/*
#include <jni.h>
#include <stdlib.h>
static const char *chars(JNIEnv *env, jstring s) { return (*env)->GetStringUTFChars(env, s, 0); }
static void release(JNIEnv *env, jstring s, const char *c) { (*env)->ReleaseStringUTFChars(env, s, c); }
static jstring string(JNIEnv *env, const char *c) { return (*env)->NewStringUTF(env, c); }
*/
import "C"

import (
	"encoding/json"
	"os"
	"unsafe"

	_ "tailscale.com/feature/androidbin" // 安卓不允许应用列出网卡
)

// Tailnet.kt 里的同名方法。open 在其他方法之前调用，只调用一次。
var app *tailnet

func text(env *C.JNIEnv, s C.jstring) string {
	c := C.chars(env, s)
	defer C.release(env, s, c)
	return C.GoString(c)
}

func answer(env *C.JNIEnv, s string) C.jstring {
	c := C.CString(s)
	defer C.free(unsafe.Pointer(c))
	return C.string(env, c)
}

func reason(env *C.JNIEnv, err error) C.jstring {
	if err == nil {
		return answer(env, "")
	}
	return answer(env, err.Error())
}

//export Java_io_github_icekale_niomate_Tailnet_open
func Java_io_github_icekale_niomate_Tailnet_open(env *C.JNIEnv, _ C.jclass, dir, name C.jstring, en C.jboolean) C.jint {
	english = en != 0
	home := text(env, dir)
	os.Setenv("HOME", home)
	// 安卓 14 起，系统证书换到了前一个目录
	os.Setenv("SSL_CERT_DIR", "/apex/com.android.conscrypt/cacerts:/system/etc/security/cacerts")
	app = newTailnet(home, text(env, name))
	port, err := app.listen()
	if err != nil {
		return -1
	}
	return C.jint(port)
}

//export Java_io_github_icekale_niomate_Tailnet_allow
func Java_io_github_icekale_niomate_Tailnet_allow(env *C.JNIEnv, _ C.jclass, server, device, public C.jstring) {
	app.allow(text(env, server), text(env, device), text(env, public))
}

//export Java_io_github_icekale_niomate_Tailnet_start
func Java_io_github_icekale_niomate_Tailnet_start(env *C.JNIEnv, _ C.jclass) C.jstring {
	_, err := app.start()
	return reason(env, err)
}

//export Java_io_github_icekale_niomate_Tailnet_status
func Java_io_github_icekale_niomate_Tailnet_status(env *C.JNIEnv, _ C.jclass) C.jstring {
	b, _ := json.Marshal(app.status())
	return answer(env, string(b))
}

//export Java_io_github_icekale_niomate_Tailnet_check
func Java_io_github_icekale_niomate_Tailnet_check(env *C.JNIEnv, _ C.jclass, server C.jstring) C.jstring {
	return reason(env, app.check(text(env, server)))
}

//export Java_io_github_icekale_niomate_Tailnet_networkChanged
func Java_io_github_icekale_niomate_Tailnet_networkChanged(*C.JNIEnv, C.jclass) { app.networkChanged() }

//export Java_io_github_icekale_niomate_Tailnet_logout
func Java_io_github_icekale_niomate_Tailnet_logout(*C.JNIEnv, C.jclass) { app.logout() }
