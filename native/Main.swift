// 起動、ウィンドウ、メニューバー

import AppKit
import SwiftUI

/// アプリの起動と終了、ウィンドウ、メニューバー
@MainActor
final class Launch: NSObject, NSApplicationDelegate, NSWindowDelegate, NSMenuDelegate {
    static let shared = Launch()
    var window: NSWindow!
    private var panels: [String: NSPanel] = [:]
    private let form = PageModel("tool")
    let sheets = PageModel("sheets"), studio = PageModel("render"), viewer = PageModel("viewer")
    private var model: Model { Engine.shared.model }

    // ---- 建物を開く ----

    /// 起動の途中に Finder から渡され、まだ開いていないファイル
    private var waiting: URL?
    private let recent = NSMenu(title: "最近使った建物")

    /// 建物か IFC を開く。メニュー、Finder、作図面へのドラッグで使う。
    func load(_ u: URL) {
        let path = u.path(percentEncoded: false)
        let other = ["lbim", "ifc"].contains(u.pathExtension.lowercased()) && path != model.path
        if other, !leave("別の建物を開く") { return }
        Engine.shared.ask(["do": "load", "path": path])
    }

    func application(_ a: NSApplication, open urls: [URL]) {
        guard let u = urls.first else { return }
        if Engine.shared.core == nil { waiting = u } else { load(u); window.makeKeyAndOrderFront(nil) }
    }

    /// 開いた建物を、最近使った建物の一覧に加える
    private func note(_ path: String) {
        guard !path.isEmpty, Settings.recent.first != path else { return }
        Settings.recent = Array(([path] + Settings.recent.filter { $0 != path }).prefix(10))
        #if !TEST
        // Dock のアイコンのメニューにも出す
        NSDocumentController.shared.noteNewRecentDocumentURL(URL(filePath: path))
        #endif
    }

    /// 「最近使った建物」のメニューを、開くたびに作り直す
    func menuNeedsUpdate(_ menu: NSMenu) {
        guard menu === recent else { return }
        menu.removeAllItems()
        let list = Settings.recent.filter { $0 != model.path && FileManager.default.fileExists(atPath: $0) }
        let name = { (p: String) in URL(filePath: p).deletingPathExtension().lastPathComponent }
        for p in list {
            // 同じ名前の建物が別の場所にもあれば、フォルダの名前で区別する
            let same = list.filter { name($0) == name(p) }.count > 1
            let i = NSMenuItem(title: name(p) + (same ? "（\(URL(filePath: p).deletingLastPathComponent().lastPathComponent)）" : ""), action: #selector(reopen(_:)), keyEquivalent: "")
            (i.target, i.representedObject, i.toolTip) = (self, p, p)
            menu.addItem(i)
        }
        if list.isEmpty {
            menu.addItem(NSMenuItem(title: "ほかの建物はありません", action: nil, keyEquivalent: ""))
        } else {
            menu.addItem(.separator())
            let i = NSMenuItem(title: "一覧を消去", action: #selector(forget), keyEquivalent: "")
            i.target = self
            menu.addItem(i)
        }
    }
    @objc private func reopen(_ i: NSMenuItem) { if let p = i.representedObject as? String { load(URL(filePath: p)) } }
    @objc private func forget() {
        Settings.recent = []
        NSDocumentController.shared.clearRecentDocuments(nil)
    }

    #if TEST
    /// 動作の確認のときは、画面を出さずにこの番号のボタンを押したことにする
    var answer: Int?
    var asked = ""
    #endif

    /// 保存していないレンダリングの画像があれば、失われる前に確かめる。続けてよければ true。
    func leave(_ what: String) -> Bool {
        guard let j = Engine.shared.ask(["do": "unsaved"]) as? JSON, j["any"] as? Bool == true else { return true }
        let busy = j["busy"] as? Bool ?? false
        let a = NSAlert()
        a.messageText = busy ? "レンダリングの途中です" : "レンダリングの画像を保存していません"
        a.informativeText = "\(what)と、\(busy ? "計算が止まり、" : "")今の画像は失われます。"
        a.addButton(withTitle: busy ? "途中の画像を保存…" : "画像を保存…")
        a.addButton(withTitle: "キャンセル")
        a.addButton(withTitle: "保存せずに\(what)").hasDestructiveAction = true
        #if TEST
        asked = a.messageText
        let r = NSApplication.ModalResponse(rawValue: 1000 + (answer ?? 1))
        #else
        let r = a.runModal()
        #endif
        switch r {
        case .alertFirstButtonReturn: return Engine.shared.ask(["do": "picture"]) as? Bool ?? false
        case .alertThirdButtonReturn: return true
        default: return false
        }
    }

    static var folder: URL { FileManager.default.homeDirectoryForCurrentUser.appending(path: "Documents/LightBIM") }

    /// 最後に更新した建物。なければ新しいファイル。
    private static var latest: String {
        let when = { (u: URL) in (try? u.resourceValues(forKeys: [.contentModificationDateKey]))?.contentModificationDate ?? .distantPast }
        let list = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: [.contentModificationDateKey])) ?? []
        return (list.filter { $0.pathExtension == "lbim" }.max { when($0) < when($1) } ?? folder.appending(path: "建物.lbim")).path(percentEncoded: false)
    }

    /// 起動したときに建物を開く。Finder や引数で指定されたもの、前に開いていたもの、最後に更新したものの順に試し、
    /// どれも開けなければ「空の建物」を開く。
    static func open(_ layer: CAMetalLayer, _ size: CGSize, _ scale: CGFloat) {
        let asked = shared.waiting
        shared.waiting = nil
        let building = asked.flatMap { $0.pathExtension.lowercased() == "lbim" ? $0.path(percentEncoded: false) : nil }
        let given = building ?? CommandLine.arguments.dropFirst().first { $0.hasSuffix(".lbim") }
        let last = UserDefaults.standard.string(forKey: "last").flatMap { FileManager.default.fileExists(atPath: $0) ? $0 : nil }
        let start = latest
        var error: String?
        for p in [given ?? last ?? start, start, folder.appending(path: "空の建物.lbim").path] {
            guard let e = Engine.shared.open(p, layer: layer, size: size, scale: scale) else { break }
            error = error ?? "\(p)\n\(e)"
        }
        // メニューには、本体から受け取った道具や分類の一覧を使う
        NSApp.mainMenu = shared.menu()
        // IFC などは、前の建物を開いてから読み込む
        if let asked, building == nil, Engine.shared.core != nil { DispatchQueue.main.async { shared.load(asked) } }
        guard let error else { return }
        // ほかの LightBIM で開いている建物は同時には開けない
        DispatchQueue.main.async {
            let a = NSAlert()
            a.messageText = Engine.shared.core == nil ? "建物を開けません" : "前の建物を開けなかったので、別の建物を開きました"
            a.informativeText = error
            a.runModal()
            if Engine.shared.core == nil { NSApp.terminate(nil) }
        }
    }

    // ---- ウィンドウ ----

    func applicationDidFinishLaunching(_ n: Notification) {
        look(Settings.look)
        let host = NSHostingController(rootView: RootView(model: model))
        host.sceneBridgingOptions = [.toolbars]
        window = NSWindow(contentViewController: host)
        window.styleMask = [.titled, .closable, .miniaturizable, .resizable]
        window.toolbarStyle = .unifiedCompact
        window.title = "LightBIM"
        window.minSize = NSSize(width: 860, height: 520)
        window.setContentSize(NSSize(width: 1320, height: 800))
        window.center()
        window.setFrameAutosaveName("main")
        window.delegate = self
        title()
        follow()
        #if TEST
        Trial.shared.begin(window)
        #else
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
        #endif
    }
    func applicationShouldTerminateAfterLastWindowClosed(_ a: NSApplication) -> Bool { true }
    /// ウィンドウを閉じるときの確認が済んだか
    private var sure = false
    func applicationShouldTerminate(_ a: NSApplication) -> NSApplication.TerminateReply { sure || leave("終了する") ? .terminateNow : .terminateCancel }
    func windowShouldClose(_ w: NSWindow) -> Bool {
        // 作図のウィンドウを閉じるとアプリも終了する
        guard w === window else { return true }
        sure = leave("終了する")
        return sure
    }
    func applicationWillTerminate(_ n: Notification) {
        if !model.path.isEmpty { UserDefaults.standard.set(model.path, forKey: "last") }
        Engine.shared.close()
    }
    func applicationDidBecomeActive(_ n: Notification) { Engine.shared.ask(["do": "front", "on": true]) }
    func applicationDidResignActive(_ n: Notification) { Engine.shared.ask(["do": "front", "on": false]) }

    /// 外観。auto なら macOS の設定に合わせる。
    private func look(_ s: String) {
        Settings.look = s
        NSApp.appearance = switch s { case "light": NSAppearance(named: .aqua); case "dark": NSAppearance(named: .darkAqua); default: nil }
    }
    @objc func look(item i: NSMenuItem) { look(i.representedObject as? String ?? "auto") }

    /// 題名の横に建物のファイルを示す。⌘を押しながらクリックすると、入っているフォルダが分かる。
    private func title() {
        withObservationTracking {
            window.title = model.building.isEmpty ? "LightBIM" : model.building
            window.representedURL = model.path.isEmpty ? nil : URL(filePath: model.path)
            note(model.path)
        } onChange: { DispatchQueue.main.async { Launch.shared.title() } }
    }

    // ---- 設定などのウィンドウ ----

    /// 小さなウィンドウを出す。同じ id のものがあれば使い回す。
    private func panel(_ id: String, _ title: String, _ size: NSSize, resizable: Bool = true, _ view: () -> some View) -> NSPanel {
        if let p = panels[id] { p.title = title; return p }
        let p = NSPanel(contentRect: NSRect(origin: .zero, size: size), styleMask: resizable ? [.titled, .closable, .resizable, .utilityWindow] : [.titled, .closable, .utilityWindow], backing: .buffered, defer: true)
        p.contentViewController = NSHostingController(rootView: view().font(.base))
        p.setContentSize(size)
        // 値を打つ欄を使うときだけキー入力を受け取り、開いたまま作図を続けられるようにする
        p.becomesKeyOnlyIfNeeded = true
        p.isFloatingPanel = true
        p.hidesOnDeactivate = true
        p.isReleasedWhenClosed = false
        p.title = title
        let f = window.frame
        p.setFrameTopLeftPoint(NSPoint(x: f.minX + 130, y: f.maxY - 90))
        panels[id] = p
        return p
    }

    /// 道具の設定。その道具で作る部材を選んでいれば、選んだ部材の設定になる。
    func settings(_ tool: String?) {
        guard let j = Engine.shared.ask(["do": "settings", "tool": tool ?? ""]) as? JSON else { return }
        form.tool = j["tool"] as? String ?? ""
        form.load()
        panel("form", form.title, NSSize(width: 350, height: 520)) { PageView(page: form, model: model).frame(minWidth: 330, minHeight: 300) }.orderFront(nil)
        rename()
    }
    private func rename() {
        withObservationTracking { panels["form"]?.title = form.title } onChange: { DispatchQueue.main.async { Launch.shared.rename() } }
    }
    /// 補助の画面。Rust の側で開いた画面をウィンドウで出し、閉じたら Rust に知らせる。
    private func follow() {
        let sizes: [String: NSSize] = ["new": NSSize(width: 470, height: 560), "checks": NSSize(width: 440, height: 460), "levels": NSSize(width: 340, height: 480), "motions": NSSize(width: 380, height: 480), "model": NSSize(width: 380, height: 380), "report": NSSize(width: 440, height: 360)]
        let now = withObservationTracking { model.asks } onChange: { DispatchQueue.main.async { Launch.shared.follow() } }
        for id in now where panels[id]?.isVisible != true {
            let page = PageModel(id)
            page.load()
            panels[id] = nil
            let p = panel(id, page.title, sizes[id] ?? NSSize(width: 370, height: 340)) { PageView(page: page, model: model).frame(minWidth: 320, minHeight: 200) }
            p.identifier = .init(id)
            p.delegate = self
            #if TEST
            p.orderFrontRegardless()
            #else
            p.makeKeyAndOrderFront(nil)
            #endif
        }
        for id in ["new", "grids", "copyup", "checks", "report", "model", "underlay", "levels", "motions"] where !now.contains(id) { panels[id]?.close() }
    }
    func windowWillClose(_ n: Notification) {
        guard let id = (n.object as? NSPanel)?.identifier?.rawValue, model.asks.contains(id) else { return }
        Engine.shared.ask(["do": "dismiss", "name": id])
    }

    @objc func openSettings() { settings(model.selected > 0 || model.tool == "Select" ? nil : model.tool) }
    @objc func finishes() { panel("finish", "材料と仕上げ", NSSize(width: 600, height: 460)) { FinishView(model: model) }.makeKeyAndOrderFront(nil) }
    /// 道具と機能の検索。開くたびに、前の言葉の残らない新しい画面を作る。
    @objc func search() {
        panels["search"] = nil
        let p = panel("search", "検索", NSSize(width: 440, height: 340), resizable: false) { SearchView(model: model) { Launch.shared.panels["search"]?.close(); Launch.shared.window.makeKeyAndOrderFront(nil) } }
        p.becomesKeyOnlyIfNeeded = false
        let f = window.frame
        p.setFrameTopLeftPoint(NSPoint(x: f.midX - 220, y: f.maxY - 100))
        p.makeKeyAndOrderFront(nil)
    }

    // ---- メニューバー ----

    /// メニューバーを作る。add はメニューバーの項目、sub は下の階層のメニューを加える。
    /// 項目の動作は、app が Swift の関数、act が Rust の機能（Action の名前で指定）、flagged がオンとオフの切り替え。
    private func menu() -> NSMenu {
        let main = NSMenu()
        func add(_ title: String, _ items: [NSMenuItem]) {
            let m = NSMenu(title: title)
            m.delegate = self
            items.forEach(m.addItem)
            let i = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            i.submenu = m
            main.addItem(i)
        }
        func sub(_ title: String, _ items: [NSMenuItem]) -> NSMenuItem {
            let i = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            let m = NSMenu(title: title)
            m.delegate = self
            items.forEach(m.addItem)
            i.submenu = m
            return i
        }
        func line() -> NSMenuItem { .separator() }
        func app(_ title: String, _ s: Selector, _ key: String = "", _ mods: NSEvent.ModifierFlags = .command, own: Bool = false) -> NSMenuItem {
            let i = NSMenuItem(title: title, action: s, keyEquivalent: key)
            i.keyEquivalentModifierMask = mods
            if own { i.target = self }
            return i
        }
        func flagged(_ title: String, _ id: String) -> NSMenuItem {
            let i = app(title, #selector(flag(_:)), own: true)
            i.representedObject = id
            return i
        }
        func act(_ title: String, _ id: String, _ key: String = "", _ mods: NSEvent.ModifierFlags = .command) -> NSMenuItem {
            let i = app(title, #selector(run(_:)), key, mods, own: true)
            i.representedObject = id
            return i
        }
        /// 1文字のキーは作図面だけで使うので、メニューには表示だけする
        func tool(_ id: String) -> NSMenuItem {
            let t = model.tools.first { $0.id == id }
            let i = act(t?.name ?? id, "Tool(\(id))")
            if let k = t?.key, !k.isEmpty { i.badge = NSMenuItemBadge(string: k) }
            return i
        }
        /// ファンクションキー（F1 など）を表す文字
        func f(_ n: Int) -> String { String(UnicodeScalar(UInt32(NSF1FunctionKey + n - 1))!) }

        recent.delegate = self
        let recents = NSMenuItem(title: recent.title, action: nil, keyEquivalent: "")
        // メニューを作り直したときは、前のものから外してから入れる
        recent.supermenu?.items.first { $0.submenu === recent }?.submenu = nil
        recents.submenu = recent

        let services = NSMenu(title: "サービス")
        NSApp.servicesMenu = services
        let serviceItem = NSMenuItem(title: "サービス", action: nil, keyEquivalent: "")
        serviceItem.submenu = services
        add("LightBIM", [
            app("LightBIM について", #selector(NSApplication.orderFrontStandardAboutPanel(_:))), line(),
            sub("トラックパッド", [act("トラックパッド用の操作", "Hand(Trackpad)"), act("マウス用の操作", "Hand(Mouse)"), line(), app("吸着したら振動で知らせる", #selector(haptic(_:)), own: true)]),
            sub("拡大と移動の速さ", model.speeds.map { act($0.name, "Speed(\($0.id))") }),
            sub("画面の動き", model.paces.map { act($0.name, "Pace(\($0.id))") }),
            line(), serviceItem, line(),
            app("LightBIM を隠す", #selector(NSApplication.hide(_:)), "h"), app("ほかを隠す", #selector(NSApplication.hideOtherApplications(_:)), "h", [.command, .option]), line(),
            app("LightBIM を終了", #selector(NSApplication.terminate(_:)), "q"),
        ])
        add("ファイル", [
            act("新しい建物…", "New", "n"), app("開く…", #selector(open), "o", own: true), recents, act("写しを保存…", "SaveCopy", "s", [.command, .shift]), line(),
            sub("IFC", [act("開いて見る…", "ViewIfc"), act("編集用に読み込む…", "OpenIfc"), line(), act("書き出す…", "Ifc")]),
            act("下図を読み込む…", "LoadUnderlay"), act("3Dモデル（glTF）を加える…", "LoadModel"), line(),
            app("閉じる", #selector(NSWindow.performClose(_:)), "w"),
        ])
        add("編集", [
            act("元に戻す", "Undo", "z"), act("やり直す", "Redo", "z", [.command, .shift]), line(),
            app("コピー", #selector(NSText.copy(_:)), "c"), app("貼り付け", #selector(NSText.paste(_:)), "v"), act("削除", "Delete"), line(),
            app("すべて選択", #selector(NSText.selectAll(_:)), "a"), act("同じ符号を選択", "SelectSame"), act("選択を反転", "Invert"), line(),
            act("移動", "Tool(Move)", "d"), act("複写", "Tool(Copy)", "d", [.command, .option]), act("回転", "Tool(Turn)", "e"), act("反転", "Tool(Mirror)"),
            tool("Parallel"), tool("Trim"), tool("Split"), act("上の階へ複写…", "CopyUp"),
            sub("その場で向きを変える", [act("90度回転", "Rotate"), act("左右反転", "MirrorX"), act("上下反転", "MirrorY")]), line(),
            act("グループにする", "Group", "g"), act("グループを解除", "Ungroup", "g", [.command, .shift]), act("部材の動き…", "Motions"), line(),
            app("材料と仕上げ…", #selector(finishes), "m", [.command, .shift], own: true), app("部材の設定…", #selector(openSettings), "t", own: true),
        ])
        add("表示", [
            act("平面", "Layout(Plan)", "1"), act("3D", "Layout(Space)", "2"), act("平面と3Dを並べる", "Layout(Split)", f(1), []), line(),
            act("1つ上の階", "LevelUp", String(UnicodeScalar(UInt32(NSUpArrowFunctionKey))!)), act("1つ下の階", "LevelDown", String(UnicodeScalar(UInt32(NSDownArrowFunctionKey))!)), line(),
            sub("3Dの範囲", [act("全体", "Range(All)"), act("この階で切断", "Range(Cut)", "y"), act("この階だけ", "Range(Only)")]),
            sub("分類ごとの表示", model.roles.map { r in let i = app(r.name, #selector(role(_:)), own: true); i.tag = r.bit; return i } + [line(), act("すべて表示", "ShowAll")]),
            flagged("平面で床を透かす", "xray"), flagged("3Dに影を付ける", "shade"), flagged("3Dをリアルに表示する", "fine"), act("見る画面", "Viewer"), line(),
            act("動きを再生／停止", "Play", "p", [.command, .option]), line(),
            sub("外観", [("macOSに合わせる", "auto"), ("ライト", "light"), ("ダーク", "dark")].map { n, k in let i = app(n, #selector(look(item:)), own: true); i.representedObject = k; return i }),
            act("全体表示", "Fit", "0"), app("左の欄", #selector(left), "9", [.command, .option], own: true), app("ナビゲータとレイヤー", #selector(navigator), "0", [.command, .option], own: true), app("左右の欄をまとめて縮める／開く", #selector(sides), f(4), [], own: true), app("道具や機能を探す…", #selector(search), "k", own: true), line(),
            app("フルスクリーン", #selector(NSWindow.toggleFullScreen(_:)), "f", [.command, .control]),
        ])
        add("作成", [
            sub("躯体", TOOLS[1].1.map(tool)), sub("建具と部品", TOOLS[2].1.map(tool)), sub("記入", TOOLS[3].1.map(tool)), line(),
            act("通り芯…", "Grids"), app("階の高さと名前…", #selector(levels), own: true), line(),
            sub("通り芯に配置", [act("交点に柱", "GridColumns"), act("通り芯に梁", "GridBeams"), act("区画に床", "GridSlabs")]),
            act("この階の部屋をまとめて作る", "AutoRooms"), act("この階の幅木と廻り縁を作る", "RoomTrims"), act("選んだ床の下に束と大引を並べる", "FloorPosts"), line(),
            act("壁の上端を屋根に合わせる／戻す", "Attach"), act("壁の内と外を入れ替える", "Reverse"), line(),
            act("躯体を点検…", "Check"),
        ])
        add("図面", [
            act("図面の下見と書き出し（PDF・DXF）", "Drawings", "3"), line(),
            sub("一覧表", model.tables.enumerated().map { n, t in let i = app(t, #selector(table(_:)), own: true); i.tag = n; return i }), line(),
            act("レンダリング", "Render", "5"), act("今の3Dの視点を保存", "SaveView"), act("視点の候補を作る", "SuggestViews"),
        ])
        add("ウィンドウ", [app("しまう", #selector(NSWindow.performMiniaturize(_:)), "m"), app("拡大／縮小", #selector(NSWindow.performZoom(_:)))])
        NSApp.windowsMenu = main.items.last?.submenu
        add("ヘルプ", [])
        NSApp.helpMenu = main.items.last?.submenu
        return main
    }

    @objc func run(_ i: NSMenuItem) { Engine.shared.run(i.representedObject as? String ?? "") }
    @objc func role(_ i: NSMenuItem) { Engine.shared.ask(["do": "role", "n": i.tag]) }
    @objc func table(_ i: NSMenuItem) { Engine.shared.ask(["do": "table", "n": i.tag]) }
    @objc func flag(_ i: NSMenuItem) { Engine.shared.ask(["do": i.representedObject as? String ?? ""]) }
    @objc func levels() { Engine.shared.ask(["do": "levels"]) }
    @objc func navigator() { model.rollRight() }
    @objc func left() { model.roll([.tools]) }
    @objc func sides() { model.roll(Panel.allCases) }
    @objc func haptic(_ i: NSMenuItem) { Settings.haptic.toggle() }
    @objc func open() {
        let p = NSOpenPanel()
        p.allowedContentTypes = [.init(filenameExtension: "lbim") ?? .data]
        p.directoryURL = model.path.isEmpty ? nil : URL(filePath: model.path).deletingLastPathComponent()
        if p.runModal() == .OK, let u = p.url { load(u) }
    }

    /// メニューを開いたときに、選べるかどうかとチェックの印を今の状態に合わせる
    @objc func validateMenuItem(_ i: NSMenuItem) -> Bool {
        let id = i.representedObject as? String ?? ""
        let m = model
        switch i.action {
        case #selector(role(_:)): i.state = m.hidden >> i.tag & 1 == 0 ? .on : .off
        case #selector(flag(_:)): i.state = ["xray": m.xray, "shade": m.shade, "fine": m.fine][id] == true ? .on : .off
        case #selector(look(item:)): i.state = id == Settings.look ? .on : .off
        case #selector(haptic(_:)): i.state = Settings.haptic ? .on : .off
        case #selector(navigator): i.state = (m.modeling ? !(m.rolled(.navigator) && m.rolled(.layers)) : m.navigator) ? .on : .off
        // 図面、表、レンダリングの画面では、左の欄を縮められない
        case #selector(left): i.state = m.rolled(.tools) ? .off : .on; return m.modeling
        case #selector(sides): return m.modeling
        case #selector(run(_:)):
            let on = ["Tool(\(m.tool))", "Layout(\(m.layout))", "Range(\(m.range))", "Hand(\(m.hand))", "Speed(\(m.speed))", "Pace(\(m.pace))"]
            i.state = on.contains(id) ? .on : .off
            if id == "Undo" { i.title = m.undo.isEmpty ? "元に戻す" : "元に戻す：\(m.undo)"; return !m.undo.isEmpty }
            if id == "Redo" { i.title = m.redo.isEmpty ? "やり直す" : "やり直す：\(m.redo)"; return !m.redo.isEmpty }
            let need = ["Delete", "SelectSame", "Tool(Move)", "Tool(Copy)", "Tool(Turn)", "Tool(Mirror)", "CopyUp", "Rotate", "MirrorX", "MirrorY", "Group", "Ungroup", "Attach", "Reverse", "FloorPosts"]
            if need.contains(id) { return m.selected > 0 }
        default: break
        }
        return true
    }
}

// 文字の欄を使っているときは文字に、作図面を使っているときは部材に対して働く
extension Canvas {
    @objc func copy(_ sender: Any?) { if engine.model.layout == "Render" { engine.copyPicture() } else { engine.run("Copy") } }
    @objc func paste(_ sender: Any?) { engine.run("Paste") }
    override func selectAll(_ sender: Any?) { engine.run("SelectAll") }
}

/// 起動用のアプリ（scripts/launcher.c）から呼ばれる
@_cdecl("light_bim_start")
public func start() -> Int32 {
    MainActor.assumeIsolated {
        let app = NSApplication.shared
        #if !TEST
        app.setActivationPolicy(.regular)
        #endif
        app.delegate = Launch.shared
        app.run()
    }
    return 0
}
