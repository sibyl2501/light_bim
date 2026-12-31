// 作図面。指とキーの入力を Rust へ渡し、Rust が直接描画する CAMetalLayer を持つ。

import AppKit
import SwiftUI

/// 作図面。描くのは Rust で、ここでは入力を渡し、次に描く時刻を管理する。
final class Canvas: NSView, NSTextInputClient {
    private let metal = CAMetalLayer()
    private var link: CADisplayLink?
    /// 次に描く時刻の予約
    private var later: DispatchWorkItem?
    /// 吸着した回数。増えたら振動で知らせる。
    private var snapped: UInt32 = 0
    /// 最後に振動させた時刻
    private var felt = 0.0
    /// 作図面の中の文字の欄に入力しているか
    private(set) var editing = false
    /// 日本語入力で変換中の文字
    private var marked = ""
    /// 最後に描いたコマにかかった時間（ms）。動作の確認に使う。
    private(set) var frames: [Double] = []
    var engine: Engine { .shared }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        metal.contentsGravity = .topLeft
        engine.canvas = self
        setAccessibilityLabel("作図面")
        setAccessibilityRole(.group)
    }
    required init?(coder: NSCoder) { fatalError() }

    override func makeBackingLayer() -> CALayer { metal }
    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    var scale: CGFloat { window?.backingScaleFactor ?? 2 }

    // ---- Finder からのドラッグ ----

    private func file(_ s: NSDraggingInfo) -> URL? {
        let list = s.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]
        return list?.first { ["lbim", "ifc", "glb", "gltf", "pdf", "dxf", "png", "jpg", "jpeg", "bmp", "webp"].contains($0.pathExtension.lowercased()) }
    }
    override func draggingEntered(_ s: NSDraggingInfo) -> NSDragOperation { file(s) == nil ? [] : .copy }
    override func performDragOperation(_ s: NSDraggingInfo) -> Bool {
        guard let u = file(s) else { return false }
        // 確認の画面を出すことがあるので、ドラッグの処理を終えてから開く
        DispatchQueue.main.async { Launch.shared.load(u) }
        return true
    }

    // ---- 大きさと描画 ----

    private var opening = false

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard let window else { link?.invalidate(); link = nil; return }
        metal.contentsScale = scale
        registerForDraggedTypes([.fileURL])
        link = displayLink(target: self, selector: #selector(tick))
        link?.add(to: .main, forMode: .common)
        NotificationCenter.default.addObserver(self, selector: #selector(seen), name: NSWindow.didChangeOcclusionStateNotification, object: window)
        start()
    }

    /// 大きさが決まってから、建物を開く
    private func start() {
        guard engine.core == nil, window != nil, bounds.width > 50, bounds.height > 50 else { return }
        // 画面の配置の途中で状態を書き換えると、ナビゲータの一覧の処理と重なるので、配置が終わってから開く
        guard !opening else { return }
        opening = true
        DispatchQueue.main.async { [self] in
            Launch.open(metal, bounds.size, scale)
            shade()
            tell()
            window?.makeFirstResponder(self)
            wake()
        }
    }

    override func setFrameSize(_ s: NSSize) {
        super.setFrameSize(s)
        if engine.core == nil { return start() }
        resize()
    }
    /// ライトとダークの切り替えに、作図面の色も合わせる
    override func viewDidChangeEffectiveAppearance() { shade() }
    func shade() { engine.ask(["do": "dark", "on": effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua]) }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        metal.contentsScale = scale
        resize()
    }
    private func resize() {
        guard bounds.width > 1, bounds.height > 1 else { return }
        _ = engine.enter { lb_resize($0, Float(bounds.width), Float(bounds.height), Float(scale)) }
        tick()
    }

    @objc private func seen() { if window?.occlusionState.contains(.visible) == true { wake() } }

    /// 上に浮かせた欄で隠れる幅（左、右、上、下）。全体表示のときに、隠れない範囲の中央に建物を置く。
    var cover: [CGFloat] = [] { didSet { if cover != oldValue { tell() } } }
    private func tell() { engine.ask(["do": "cover", "by": cover.map(Double.init)]) }

    /// 次の画面の更新で描く
    func wake() {
        later?.cancel()
        link?.isPaused = false
    }

    /// 画面の更新に合わせて1コマ描き、次に描く時刻を決める
    @objc private func tick() {
        let start = CACurrentMediaTime()
        guard let f = engine.enter({ lb_draw($0) }) else { return }
        if frames.count < 20_000 { frames.append((CACurrentMediaTime() - start) * 1000) }
        // 描く必要がなくなったら止め、CPUもGPUも使わない
        if f.wait != 0 { link?.isPaused = true }
        if f.wait > 0 {
            let w = DispatchWorkItem { [weak self] in self?.wake() }
            later = w
            DispatchQueue.main.asyncAfter(deadline: .now() + f.wait, execute: w)
        }
        [NSCursor.arrow, .openHand, .closedHand, .dragCopy, .columnResize, .iBeam, .pointingHand][Int(min(f.cursor, 6))].set()
        if editing != (f.editing != 0) {
            editing.toggle()
            marked = ""
            inputContext?.discardMarkedText()
        }
        if f.snapped != snapped {
            snapped = f.snapped
            feel()
        }
        engine.refresh()
    }

    func clearFrames() { frames = [] }

    /// 点や線に吸着したことを、トラックパッドの振動で知らせる
    private func feel() {
        let now = CACurrentMediaTime()
        guard now - felt > 0.08, Settings.haptic else { return }
        felt = now
        NSHapticFeedbackManager.defaultPerformer.perform(.alignment, performanceTime: .now)
    }

    func focus() { window?.makeFirstResponder(self) }

    // ---- 指とカーソル ----

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    private func mods(_ e: NSEvent) -> UInt32 {
        let f = e.modifierFlags
        return (f.contains(.shift) ? 1 : 0) | (f.contains(.control) ? 2 : 0) | (f.contains(.option) ? 4 : 0) | (f.contains(.command) ? 8 : 0)
    }

    /// 入力を Rust に渡し、次の更新で描き直す。kind の番号は light_bim.h にある。
    private func send(_ e: NSEvent, _ kind: UInt32, _ change: (inout LightBimInput) -> Void = { _ in }) {
        var i = LightBimInput()
        i.kind = kind
        i.mods = mods(e)
        if kind < 7 {
            let p = convert(e.locationInWindow, from: nil)
            (i.x, i.y) = (Float(p.x), Float(p.y))
        }
        change(&i)
        _ = engine.enter { lb_input($0, &i) }
        wake()
    }

    /// 上に浮かせた欄にカーソルがあるときは、下の部材を指したことにしない
    override func mouseMoved(with e: NSEvent) { send(e, window?.contentView?.superview?.hitTest(e.locationInWindow) === self ? 0 : 6) }
    override func mouseDragged(with e: NSEvent) { send(e, 0) }
    override func rightMouseDragged(with e: NSEvent) { send(e, 0) }
    override func mouseEntered(with e: NSEvent) { mouseMoved(with: e) }
    override func mouseExited(with e: NSEvent) { send(e, 6) }
    override func mouseDown(with e: NSEvent) { focus(); send(e, 1) }
    override func mouseUp(with e: NSEvent) { send(e, 2) }
    override func rightMouseDown(with e: NSEvent) { focus(); send(e, 1) { $0.button = 1 } }
    override func rightMouseUp(with e: NSEvent) { send(e, 2) { $0.button = 1 } }
    override func smartMagnify(with e: NSEvent) { send(e, 5) }
    override func magnify(with e: NSEvent) { send(e, 4) { $0.dx = Float(e.magnification) } }
    /// button には、スクロールの段階を入れる（light_bim.h）：0 指の始まり、1 途中、2 終わり、3 惰性、4 ホイール
    override func scrollWheel(with e: NSEvent) {
        send(e, 3) {
            ($0.dx, $0.dy) = (Float(e.scrollingDeltaX), Float(e.scrollingDeltaY))
            $0.button = if !e.hasPreciseScrollingDeltas { 4 }
                else if !e.momentumPhase.isEmpty { 3 }
                else if !e.phase.isDisjoint(with: [.began, .mayBegin]) { 0 }
                else if !e.phase.isDisjoint(with: [.ended, .cancelled]) { 2 }
                else { 1 }
        }
    }

    // ---- キー ----

    /// 作図の間は日本語入力を使わない。寸法を打って Enter を1回押せば確定する。
    override var inputContext: NSTextInputContext? { editing ? super.inputContext : nil }

    private func key(_ e: NSEvent, _ kind: UInt32) {
        send(e, kind) {
            $0.code = UInt32(e.keyCode)
            $0.character = e.charactersIgnoringModifiers?.unicodeScalars.first?.value ?? 0
            $0.repeats = e.isARepeat ? 1 : 0
        }
    }
    /// 文字の欄を編集している間は、日本語入力に渡す。⌘ と組み合わせたキーは、いつも本体へ送る。
    override func keyDown(with e: NSEvent) {
        if editing, !e.modifierFlags.contains(.command) {
            pressed = e
            interpretKeyEvents([e])
            pressed = nil
        } else {
            key(e, 7)
        }
    }
    override func keyUp(with e: NSEvent) { key(e, 8) }
    override func flagsChanged(with e: NSEvent) { send(e, 9) }
    override func cancelOperation(_ sender: Any?) {}

    // ---- 作図面の中にある文字の欄（部屋の名前など）への日本語入力 ----

    /// 日本語入力に渡しているキー。文字にならないキー（矢印など）は、これを使って本体へ送り直す（doCommand）。
    private var pressed: NSEvent?
    private func text(_ s: Any, _ kind: UInt32) {
        let t = (s as? NSAttributedString)?.string ?? s as? String ?? ""
        _ = engine.enter { lb_text($0, t, kind) }
        wake()
    }
    func insertText(_ s: Any, replacementRange: NSRange) { text(s, marked.isEmpty ? 0 : 2); marked = "" }
    func setMarkedText(_ s: Any, selectedRange: NSRange, replacementRange: NSRange) {
        marked = (s as? NSAttributedString)?.string ?? s as? String ?? ""
        text(marked, 1)
    }
    func unmarkText() { if !marked.isEmpty { text(marked, 2); marked = "" } }
    override func doCommand(by selector: Selector) { if let e = pressed { key(e, 7) } }
    func hasMarkedText() -> Bool { !marked.isEmpty }
    func markedRange() -> NSRange { marked.isEmpty ? NSRange(location: NSNotFound, length: 0) : NSRange(location: 0, length: marked.utf16.count) }
    func selectedRange() -> NSRange { NSRange(location: marked.utf16.count, length: 0) }
    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }
    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? { nil }
    func characterIndex(for point: NSPoint) -> Int { NSNotFound }
    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        let p = window?.mouseLocationOutsideOfEventStream ?? .zero
        return window?.convertToScreen(NSRect(origin: p, size: CGSize(width: 1, height: 18))) ?? .zero
    }
}

/// SwiftUI の画面に作図面を入れる
struct CanvasView: NSViewRepresentable {
    let cover: [CGFloat]
    func makeNSView(context: Context) -> Canvas { Canvas(frame: .zero) }
    func updateNSView(_ v: Canvas, context: Context) {
        // 画面の配置の途中で状態を書き換えないように、終わってから伝える
        let c = cover
        DispatchQueue.main.async { v.cover = c }
    }
}
