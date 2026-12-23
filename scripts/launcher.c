// LightBIM.app の実行ファイル。隣にある「LightBIM_内部」フォルダの本体を読み込んで起動する。
// 本体を更新しても、このアプリは作り直さなくてよい。
#include <CoreFoundation/CoreFoundation.h>
#include <dlfcn.h>
#include <limits.h>
#include <mach-o/dyld.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define BODY "LightBIM_内部/liblight_bim.dylib"

static int stop(const char *text) {
    fprintf(stderr, "%s\n", text);
    CFStringRef s = CFStringCreateWithCString(NULL, text, kCFStringEncodingUTF8);
    CFUserNotificationDisplayAlert(0, kCFUserNotificationStopAlertLevel, NULL, NULL, NULL, CFSTR("LightBIM を起動できません"), s ? s : CFSTR(""), CFSTR("閉じる"), NULL, NULL, NULL);
    return 1;
}

int main(void) {
    char raw[PATH_MAX], self[PATH_MAX], path[2][PATH_MAX + 64];
    uint32_t size = sizeof raw;
    if (_NSGetExecutablePath(raw, &size) != 0 || !realpath(raw, self)) return stop("アプリの場所が分かりません。");
    // …/LightBIM.app/Contents/MacOS/LightBIM から4つ上が、アプリの置かれたフォルダ
    for (int i = 0; i < 4; i++) {
        char *cut = strrchr(self, '/');
        if (cut) *cut = 0;
    }
    snprintf(path[0], sizeof path[0], "%s/" BODY, self);
    // アプリだけを別の場所へ移したときは、デスクトップのフォルダを使う
    const char *home = getenv("HOME");
    snprintf(path[1], sizeof path[1], "%s/Desktop/" BODY, home ? home : "");
    for (int i = 0; i < 2; i++) {
        if (access(path[i], R_OK) != 0) continue;
        void *body = dlopen(path[i], RTLD_NOW | RTLD_LOCAL);
        if (!body) return stop(dlerror());
        int (*start)(void) = (int (*)(void))dlsym(body, "light_bim_start");
        if (!start) return stop("「LightBIM_内部」フォルダの中身が、このアプリと合いません。");
        return start();
    }
    return stop("「LightBIM_内部」フォルダが見つかりません。LightBIM.app と同じ場所（またはデスクトップ）に置いてください。");
}
