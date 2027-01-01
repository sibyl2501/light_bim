// Rust の本体を呼び出し、受け取った状態を画面の部品に渡す。

import AppKit
import Observation
import SwiftUI

typealias JSON = [String: Any]

/// 一覧の1つ：道具、機能、階、図面など。key は短く添える文字（キー、階高など）、alias は検索に使う別の名前。
struct Item: Identifiable, Hashable {
    let id: String
    let name: String
    var key = ""
    var alias = ""
    init(_ j: JSON) {
        id = (j["id"] as? String) ?? "\(j["id"] ?? "")"
        name = j["name"] as? String ?? ""
        key = j["key"] as? String ?? ""
        alias = j["alias"] as? String ?? ""
    }
}

/// 別のスレッドで進めている読み込み。part は、分かるときだけ、終わった割合。
struct Job: Equatable { let text: String; let part: Double? }
/// 部材の動きの再生：表示している時刻と、終わりの時刻（秒）
struct Motion: Equatable { let time, end: Double; let running: Bool }
/// レンダリングの進み具合。button は押せるボタンの名前で、なければ空。
struct Work: Equatable { let done: Double; let text, button: String; let busy: Bool }

/// 画面に出す状態。項目ごとに、変わったときだけ書き換えて、関係のない部品を作り直さないようにする。
@Observable @MainActor
final class Model {
    var tool = "Select"
    var layout = "Plan"
    var level = 0
    var range = "All"
    var levels: [Item] = []
    var sections: [Item] = []
    var elevations: [Item] = []
    /// 保存した視点
    var scenes: [Item] = []
    var tables: [String] = []
    var view: Int?
    var table: Int?
    var hint = ""
    var notice = ""
    var trouble = ""
    var building = ""
    var path = ""
    var parts = ""
    var chosen = ""
    var selected = 0
    var meter = ""
    var rendering = ""
    /// レンダリングの残り時間
    var left = ""
    var job: Job?
    var undo = ""
    var redo = ""
    var hidden = 0
    /// 隠している符号と、編集の回数。レイヤーの一覧に使う。
    var veiled: [Int] = []
    var edits = 0
    var xray = true
    var fine = false
    var shade = false
    /// 部材の動き：表示している時刻、終わりの時刻（秒）、再生中か。動く部材がなければ nil。
    var motion: Motion?
    var hand = ""
    var speed = ""
    var pace = ""
    /// 設定の画面を作り直す目印
    var form = ""
    /// メニューなどから操作を呼ぶたびに増やし、開いている設定の画面を作り直す
    var tick = 0
    /// 開いている補助の画面
    var asks: [String] = []
    var viewer = false
    /// レンダリングの終わった割合と説明
    var work: Work?
    /// 開いたことのある図面と表。タブに出す。
    var lastView: Int?
    var lastTable: Int?
    var rendered = false
    /// 図面、表、レンダリングの画面に、ナビゲータとレイヤーを出すか
    var navigator = true
    /// 見出しだけに縮めている欄（平面と3Dの画面）。次に起動したときも引き継ぐ。
    var rolled = Settings.rolled { didSet { Settings.rolled = rolled } }
    var modeling: Bool { ["Plan", "Space", "Split"].contains(layout) }
    func rolled(_ p: Panel) -> Bool { modeling && rolled.contains(p.rawValue) }

    /// 欄を縮めるか開く。1つでも開いていれば、すべて縮める。
    func roll(_ list: [Panel]) {
        let ids = Set(list.map(\.rawValue))
        withAnimation(NSWorkspace.shared.accessibilityDisplayShouldReduceMotion ? nil : .easeOut(duration: 0.18)) {
            if ids.isSubset(of: rolled) { rolled.subtract(ids) } else { rolled.formUnion(ids) }
        }
    }
    /// 右の欄。図面などの画面では、縮めても場所が空かないので、全体を消す。
    func rollRight() { if modeling { roll([.navigator, .layers]) } else { navigator.toggle() } }

    var tools: [Item] = []
    var actions: [Item] = []
    var roles: [(bit: Int, name: String)] = []
    var speeds: [Item] = []
    var paces: [Item] = []

    func name(of tool: String) -> String { tools.first { $0.id == tool }?.name ?? "" }
    var levelName: String { levels.first { $0.id == "\(level)" }?.name ?? "" }

    /// Rust の lb_state が返した状態を取り込む。値の変わった項目だけを書き換える。
    func take(_ j: JSON) {
        func set<T: Equatable>(_ k: ReferenceWritableKeyPath<Model, T>, _ v: T) { if self[keyPath: k] != v { self[keyPath: k] = v } }
        func text(_ k: String) -> String { j[k] as? String ?? "" }
        set(\.tool, text("tool")); set(\.layout, text("layout")); set(\.range, text("range"))
        // レンダリングの間は、保存した視点の階に一時的に替わるので、平面のタブの階は変えない
        if layout != "Render" { set(\.level, j["level"] as? Int ?? 0) }
        if let nav = j["nav"] as? JSON {
            let list = { (k: String) in (nav[k] as? [JSON] ?? []).map(Item.init) }
            set(\.levels, list("levels")); set(\.sections, list("sections")); set(\.elevations, list("elevations")); set(\.scenes, list("scenes"))
        }
        set(\.view, j["view"] as? Int); set(\.table, j["table"] as? Int)
        if view != nil { set(\.lastView, view) }
        if table != nil { set(\.lastTable, table) }
        if layout == "Render" { set(\.rendered, true) }
        set(\.hint, text("hint")); set(\.notice, text("notice")); set(\.trouble, text("trouble"))
        set(\.building, text("building")); set(\.path, text("path")); set(\.parts, text("parts"))
        set(\.chosen, text("chosen")); set(\.selected, j["selected"] as? Int ?? 0)
        set(\.meter, text("meter")); set(\.rendering, text("rendering")); set(\.left, text("left"))
        set(\.job, (j["job"] as? JSON).map { Job(text: $0["text"] as? String ?? "", part: $0["part"] as? Double) })
        set(\.undo, text("undo")); set(\.redo, text("redo"))
        set(\.hidden, j["hidden"] as? Int ?? 0); set(\.veiled, j["veiled"] as? [Int] ?? []); set(\.edits, j["edits"] as? Int ?? 0)
        set(\.xray, j["xray"] as? Bool ?? false); set(\.fine, j["fine"] as? Bool ?? false); set(\.shade, j["shade"] as? Bool ?? false)
        set(\.motion, (j["motion"] as? [Any]).flatMap { m in m.count == 3 ? Motion(time: m[0] as? Double ?? 0, end: m[1] as? Double ?? 0, running: m[2] as? Bool ?? false) : nil })
        set(\.hand, text("hand")); set(\.speed, text("speed")); set(\.pace, text("pace"))
        set(\.form, text("form"))
        set(\.asks, j["asks"] as? [String] ?? [])
        set(\.viewer, j["viewer"] as? Bool ?? false)
        set(\.work, (j["work"] as? [Any]).flatMap { w in w.count == 4 ? Work(done: w[0] as? Double ?? 0, text: w[1] as? String ?? "", button: w[2] as? String ?? "", busy: w[3] as? Bool ?? false) : nil })
    }
}

/// Rust の本体。呼び出しの途中でファイルを選ぶ画面などが開くと、待っている間に次の呼び出しが来るので、重ねて呼ばないようにする。
@MainActor
final class Engine {
    static let shared = Engine()
    let model = Model()
    private(set) var core: OpaquePointer?
    /// 本体を呼び出している途中か
    private var busy = false
    weak var canvas: Canvas?

    /// 建物を開き、道具や機能の一覧を受け取る。開けなければ理由を返す。
    func open(_ path: String, layer: CAMetalLayer, size: CGSize, scale: CGFloat) -> String? {
        core = lb_open(path, Unmanaged.passUnretained(layer).toOpaque(), Float(size.width), Float(size.height), Float(scale)) {
            // 図面の書き出しなど、Rust の別のスレッドの処理から呼ばれる
            DispatchQueue.main.async { MainActor.assumeIsolated { Engine.shared.canvas?.wake() } }
        }
        guard core != nil else { return take(lb_error()) ?? "開けません" }
        if let c = ask(["do": "catalog"]) as? JSON {
            let list = { (k: String) in (c[k] as? [JSON] ?? []).map(Item.init) }
            (model.tools, model.actions, model.speeds, model.paces) = (list("tools"), list("actions"), list("speeds"), list("paces"))
            model.roles = (c["roles"] as? [JSON] ?? []).map { ($0["n"] as? Int ?? 0, $0["name"] as? String ?? "") }
            model.tables = c["tables"] as? [String] ?? []
        }
        refresh()
        return nil
    }

    func close() {
        if let c = core, !busy { lb_close(c); core = nil }
    }

    /// Rust から受け取った文字列を Swift の文字列に直し、元の領域を解放する
    private func take(_ p: UnsafeMutablePointer<CChar>?) -> String? {
        guard let p else { return nil }
        defer { lb_free(p) }
        return String(cString: p)
    }

    /// 本体を呼ぶ。すでに呼び出しの途中なら何もせず nil を返す。
    func enter<T>(_ f: (OpaquePointer) -> T) -> T? {
        guard let core, !busy else { return nil }
        busy = true
        defer { busy = false }
        return f(core)
    }

    /// 本体に命令を送り、答えを受け取る。命令の種類は "do" で決まる（src/app/native.rs）。
    @discardableResult
    func ask(_ j: JSON) -> Any? {
        guard let data = try? JSONSerialization.data(withJSONObject: j), let s = String(data: data, encoding: .utf8) else { return nil }
        let out = enter { take(lb_command($0, s)) } ?? nil
        canvas?.wake()
        return out.flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8), options: .fragmentsAllowed) }
    }

    /// 本体の状態を読み取って、画面に反映する
    func refresh() {
        guard let s = enter({ take(lb_state($0)) }) ?? nil, let j = try? JSONSerialization.jsonObject(with: Data(s.utf8)) as? JSON else { return }
        model.take(j)
    }

    /// レンダリングの画像を、ほかのアプリに貼り付けられるようにする
    func copyPicture() {
        let file = FileManager.default.temporaryDirectory.appending(path: "LightBIM-\(UUID().uuidString).png")
        defer { try? FileManager.default.removeItem(at: file) }
        guard ask(["do": "picture", "path": file.path(percentEncoded: false)]) as? Bool == true, let data = try? Data(contentsOf: file) else { return }
        board.clearContents()
        board.setData(data, forType: .png)
    }
    #if TEST
    /// 確認のときは、使っているクリップボードの中身を変えない
    let board = NSPasteboard(name: .init("LightBIM-test"))
    #else
    let board = NSPasteboard.general
    #endif

    /// メニューやボタンの機能を実行する。name は Rust の Action の名前。
    func run(_ name: String) {
        // 開いている建物が替わる操作
        if ["New", "ViewIfc", "OpenIfc"].contains(name), !Launch.shared.leave("別の建物を開く") { return }
        ask(["do": "run", "name": name])
        model.tick += 1
        canvas?.focus()
    }
}
