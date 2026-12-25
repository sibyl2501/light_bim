// Rust の本体（src/app/native.rs）を Swift から使うための関数。
// すべてメインのスレッドから呼ぶ。返された文字列は lb_free で解放する。
#pragma once
#include <stdint.h>

typedef struct LightBim LightBim;

// 1回分の入力
typedef struct {
    uint32_t kind;      // 0 カーソルの移動、1 ボタンを押した、2 離した、3 スクロール、4 拡大、5 2本指のダブルタップ、6 カーソルが外へ出た、7 キーを押した、8 キーを離した、9 修飾キー
    uint32_t mods;      // 1 Shift、2 Control、4 Option、8 Command
    float x, y;         // 作図面の左上からの位置（ポイント）
    float dx, dy;       // スクロールの量。拡大では dx が増分。
    uint32_t button;    // 0 主ボタン、1 副ボタン。スクロールでは 0 指の始まり、1 途中、2 終わり、3 惰性、4 ホイール
    uint32_t code;      // キーの番号（NSEvent.keyCode）
    uint32_t character; // キーの文字。なければ 0
    uint32_t repeats;
} LightBimInput;

typedef struct {
    double wait;        // 次に描くまでの秒数。0 ならすぐ、負なら次の入力まで描かない
    uint32_t cursor;    // 0 矢印、1 開いた手、2 つかむ手、3 複写、4 左右の幅、5 文字、6 指さし
    uint32_t snapped;   // 点に吸着するたびに増える番号
    uint32_t editing;   // 作図面の中の、文字の欄を編集しているか
} LightBimFrame;

LightBim *lb_open(const char *path, void *layer, float w, float h, float scale, void (*wake)(void));
char *lb_error(void);
void lb_close(LightBim *);
void lb_resize(LightBim *, float w, float h, float scale);
void lb_input(LightBim *, const LightBimInput *);
// 文字の欄への入力。kind は 0 確定した文字、1 変換中の文字、2 変換の確定
void lb_text(LightBim *, const char *text, uint32_t kind);
LightBimFrame lb_draw(LightBim *);
char *lb_state(LightBim *);
char *lb_command(LightBim *, const char *json);
void lb_free(char *);
