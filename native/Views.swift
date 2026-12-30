// 道具、タブ、ナビゲータ、画面の下の帯

import AppKit
import SwiftUI

/// 画面の文字の大きさ。見出しも同じ大きさにし、太さと濃さで区別する。別の大きさにするのは検索の欄だけ。
let TEXT: CGFloat = 11
extension Font {
    static let base = Font.system(size: TEXT)
}
extension Color {
    /// マウスを重ねた項目の背景
    static let hover = Color.primary.opacity(0.08)
}

/// ウィンドウの全体：左に道具か設定、中央にタブと作図面、右にナビゲータとレイヤー、下に帯
struct RootView: View {
    let model: Model
    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                if let p = side { SidePage(page: p, model: model).id(p.name) } else { ToolPalette(model: model) }
                Divider()
                VStack(spacing: 0) {
                    TabStrip(model: model)
                    // 表を出している間も作図面は残し、戻ったときにすぐ描けるようにする
                    ZStack {
                        CanvasView()
                        if model.layout == "Tables" { TablePage(model: model) }
                    }
                    if let m = model.motion, ["Space", "Render"].contains(model.layout) {
                        Divider()
                        MotionBar(motion: m, busy: model.layout == "Render" && model.work?.busy == true)
                    }
                }
                if model.navigator {
                    Divider()
                    // 図の一覧とレイヤー。境目をドラッグして高さを変えられる。
                    VSplitView {
                        Navigator(model: model).frame(minHeight: 120, idealHeight: 420)
                        LayerPane(model: model).frame(minHeight: 120, idealHeight: 300)
                    }.frame(width: 200)
                }
            }
            Divider()
            StatusBar(model: model)
        }
        .font(.base)
        .toolbar { bar }
    }

    /// 部材を描かない画面では、左に道具の代わりにその画面の設定を出す
    private var side: PageModel? {
        switch model.layout {
        case "Sheets": Launch.shared.sheets
        case "Render": Launch.shared.studio
        case "Tables": nil
        default: model.viewer ? Launch.shared.viewer : nil
        }
    }

    @ToolbarContentBuilder private var bar: some ToolbarContent {
        ToolbarItemGroup(placement: .navigation) {
            Button("元に戻す", systemImage: "arrow.uturn.backward") { Engine.shared.run("Undo") }.disabled(model.undo.isEmpty).help("元に戻す　⌘Z")
            Button("やり直す", systemImage: "arrow.uturn.forward") { Engine.shared.run("Redo") }.disabled(model.redo.isEmpty).help("やり直す　⇧⌘Z")
        }
        ToolbarItemGroup {
            Picker("3Dの範囲", selection: Binding(get: { model.range }, set: { Engine.shared.run("Range(\($0))") })) {
                Text("全体").tag("All"); Text("この階で切断").tag("Cut"); Text("この階だけ").tag("Only")
            }.pickerStyle(.menu).disabled(model.layout == "Plan").help("3Dで表示する高さの範囲")
            Toggle("影", systemImage: "shadow", isOn: Binding(get: { model.shade }, set: { _ in Engine.shared.ask(["do": "shade"]) })).disabled(model.layout == "Plan").help("3Dに、日時の設定に合わせた影を付ける")
            Button("全体表示", systemImage: "arrow.up.left.and.arrow.down.right") { Engine.shared.run("Fit") }.help("全体が入るように表示　⌘0")
            Button("平面と3Dを並べる", systemImage: "rectangle.split.2x1") { Engine.shared.run(model.layout == "Split" ? "Layout(Plan)" : "Layout(Split)") }.help("平面と3Dを並べる　F1")
        }
        ToolbarSpacer(.fixed)
        ToolbarItemGroup {
            Button("検索", systemImage: "magnifyingglass") { Launch.shared.search() }.help("道具や機能を名前で探す　⌘K")
            Button("ナビゲータ", systemImage: "sidebar.right") { model.navigator.toggle() }.help("ナビゲータの表示を切り替える　⌥⌘0")
        }
    }
}

// ---- 左の道具 ----

let TOOLS: [(String, [String])] = [
    ("", ["Select", "Trim"]),
    ("躯体", ["Column", "Beam", "Wall", "Slab", "Roof", "Stair", "Footing", "Slant", "Spread", "Void"]),
    ("建具と部品", ["Opening", "Curtain", "Railing", "Object"]),
    ("記入", ["Room", "Dim", "Line", "Underlay"]),
]

struct ToolPalette: View {
    let model: Model
    private let columns = Array(repeating: GridItem(.fixed(ToolTile.size.width), spacing: 4), count: 2)
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(TOOLS, id: \.0) { group in
                    if !group.0.isEmpty { Text(group.0).fontWeight(.semibold).foregroundStyle(.secondary).padding(.top, 10).padding(.leading, 6) }
                    LazyVGrid(columns: columns, alignment: .leading, spacing: 4) {
                        ForEach(group.1, id: \.self) { id in ToolTile(id: id, item: model.tools.first { $0.id == id }, on: model.tool == id) }
                    }
                }
            }.padding(.horizontal, 7).padding(.vertical, 8)
        }.scrollIndicators(.never).frame(width: ToolTile.size.width * 2 + 18).background(.background.secondary)
    }
}

/// 道具1つ。選んでいる道具はアクセントカラー、マウスを重ねた道具は薄い灰色の、角の丸い背景で示す。
struct ToolTile: View {
    static let size = CGSize(width: 51, height: 46)
    let id: String
    let item: Item?
    let on: Bool
    @State private var over = false
    var body: some View {
        VStack(spacing: 3) {
            ToolIcon(id: id).stroke(style: StrokeStyle(lineWidth: 1.1, lineCap: .round, lineJoin: .round)).frame(width: 21, height: 21)
            Text(item?.name ?? id).fontWeight(on ? .medium : .regular).lineLimit(1).minimumScaleFactor(0.8)
        }
        .padding(.horizontal, 2)
        .frame(width: Self.size.width, height: Self.size.height)
        .foregroundStyle(on ? Color(nsColor: .alternateSelectedControlTextColor) : .primary)
        .background(on ? Color.accentColor : over ? .hover : .clear, in: .rect(cornerRadius: 10, style: .continuous))
        .overlay(ToolClick(id: id))
        .onHover { over = $0 }
        .animation(.easeOut(duration: 0.12), value: over)
        .help("\(item?.name ?? "")　\(item?.key ?? "")\n\(id == "Select" ? "" : "ダブルクリックで設定、2本指のクリックで符号の一覧")")
        .accessibilityElement().accessibilityLabel(item?.name ?? id).accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { Engine.shared.run("Tool(\(id))") }
        .accessibilityAction(named: "設定を開く") { Launch.shared.settings(id) }
    }
}

/// クリックで道具を選び、ダブルクリックで設定を開く。1回目のクリックに待ち時間を入れないように、AppKit で受け取る。
struct ToolClick: NSViewRepresentable {
    let id: String
    final class Catcher: NSView {
        var id = ""
        override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
        override func mouseDown(with e: NSEvent) {
            if e.clickCount == 2, id != "Select" { Launch.shared.settings(id) } else if e.clickCount == 1 { Engine.shared.run("Tool(\(id))") }
        }
        override func rightMouseDown(with e: NSEvent) {
            guard let list = Engine.shared.ask(["do": "types", "tool": id]) as? [JSON], !list.isEmpty else { return }
            let menu = NSMenu()
            for o in list {
                let i = NSMenuItem(title: o["name"] as? String ?? "", action: #selector(choose(_:)), keyEquivalent: "")
                (i.target, i.tag, i.state) = (self, o["id"] as? Int ?? 0, o["on"] as? Bool == true ? .on : .off)
                menu.addItem(i)
            }
            NSMenu.popUpContextMenu(menu, with: e, for: self)
        }
        @objc func choose(_ i: NSMenuItem) {
            Engine.shared.ask(["do": "type", "tool": id, "id": i.tag])
            // 選んだ部材の符号を替えたときは、選択を保つために道具を切り替えない
            if Engine.shared.model.selected == 0 { Engine.shared.run("Tool(\(id))") }
        }
    }
    func makeNSView(context: Context) -> Catcher { let v = Catcher(); v.id = id; return v }
    func updateNSView(_ v: Catcher, context: Context) { v.id = id }
}

// ---- 中央のタブ ----

struct TabStrip: View {
    let model: Model
    private var now: String { model.layout == "Split" ? "Plan" : model.layout }
    var body: some View {
        Picker("表示", selection: Binding(get: { now }, set: go)) {
            Text(model.layout == "Split" ? "\(model.levelName)｜3D" : model.levelName).tag("Plan")
            Text("3D").tag("Space")
            if model.lastView != nil || now == "Sheets" { Text(viewName).tag("Sheets") }
            if model.lastTable != nil { Text(model.lastTable.map { model.tables[$0] } ?? "一覧表").tag("Tables") }
            if model.rendered { Text(model.rendering.isEmpty ? "レンダリング" : model.rendering).tag("Render") }
        }
        .pickerStyle(.tabs).labelsHidden().padding(.horizontal, 8).padding(.vertical, 4).frame(maxWidth: .infinity, alignment: .leading)
    }
    private var viewName: String { (model.sections + model.elevations).first { $0.id == model.lastView.map(String.init) }?.name ?? "図面" }
    private func go(_ t: String) {
        switch t {
        case "Sheets":
            if let n = model.lastView { Engine.shared.ask(["do": "view", "n": n]) } else { Engine.shared.run("Drawings") }
        case "Tables": Engine.shared.ask(["do": "table", "n": model.lastTable ?? 0])
        case "Render": Engine.shared.run("Render")
        default: Engine.shared.run("Layout(\(t))")
        }
    }
}

/// 3Dの下の欄：部材の動きの再生と、時刻のつまみ
struct MotionBar: View {
    let motion: Motion
    /// レンダリングの計算中は、時刻を変えられない
    let busy: Bool
    private func shown(_ t: Double) -> String { t.formatted(.number.precision(.fractionLength(1))) }
    var body: some View {
        HStack(spacing: 10) {
            Button(motion.running ? "停止" : "再生", systemImage: motion.running ? "pause.fill" : "play.fill") { Engine.shared.run("Play") }
                .labelStyle(.iconOnly).buttonStyle(.borderless).help("部材の動きを再生／停止　⌥⌘P")
            Slider(value: Binding(get: { motion.time }, set: { Engine.shared.ask(["do": "seek", "to": $0]) }), in: 0...max(motion.end, 0.1)).accessibilityLabel("動きの時刻")
            Text("\(shown(motion.time)) / \(shown(motion.end)) 秒").foregroundStyle(.secondary).fixedSize()
            Button("部材の動き", systemImage: "slider.horizontal.3") { Engine.shared.run("Motions") }.labelStyle(.iconOnly).buttonStyle(.borderless).help("動かす部材、時刻、距離の設定")
        }
        .monospacedDigit().controlSize(.small).disabled(busy).padding(.horizontal, 12).frame(height: 28)
    }
}

// ---- 右のナビゲータ ----

struct Navigator: View {
    let model: Model
    @AppStorage("nav.sections") private var sections = true
    @AppStorage("nav.elevations") private var elevations = true
    @AppStorage("nav.tables") private var tables = true
    private var now: String? {
        switch model.layout {
        case "Plan", "Split": "level \(model.level)"
        case "Space": "3D"
        case "Sheets": model.view.map { "view \($0)" }
        case "Tables": model.table.map { "table \($0)" }
        default: nil
        }
    }
    var body: some View {
        List(selection: Binding(get: { now }, set: { s in
            // 一覧の処理の途中で内容を書き換えないように、終わってから開く
            if let s { DispatchQueue.main.async { go(s) } }
        })) {
            Section {
                ForEach(model.levels) { l in
                    HStack {
                        Text(l.name)
                        Spacer(minLength: 4)
                        Text(l.key).monospacedDigit().foregroundStyle(.secondary).help("階高（上の階の床までの高さ）")
                    }.tag("level \(l.id)").contextMenu { Button("階の高さと名前…") { Launch.shared.levels() } }
                }
            } header: {
                HStack {
                    Text("平面図")
                    Spacer()
                    Button("階の設定", systemImage: "slider.horizontal.3") { Launch.shared.levels() }.labelStyle(.iconOnly).buttonStyle(.borderless).help("階ごとの高さと名前、階の追加と削除")
                }
            }
            Section("断面図", isExpanded: $sections) { ForEach(model.sections) { Text($0.name).tag("view \($0.id)") } }
            Section("立面図", isExpanded: $elevations) { ForEach(model.elevations) { Text($0.name).tag("view \($0.id)") } }
            Section("3D") {
                Text("建物全体").tag("3D")
                ForEach(model.scenes) { Text($0.name).tag("scene \($0.id)") }
            }
            Section("一覧表", isExpanded: $tables) { ForEach(Array(model.tables.enumerated()), id: \.offset) { Text($1).tag("table \($0)") } }
        }
        .listStyle(.sidebar).environment(\.sidebarRowSize, .small)
    }
    private func go(_ s: String) {
        let p = s.split(separator: " ")
        switch p[0] {
        case "level": Engine.shared.ask(["do": "level", "id": Int(p[1]) ?? 0])
        case "view": Engine.shared.ask(["do": "view", "n": Int(p[1]) ?? 0])
        case "scene": Engine.shared.ask(["do": "scene", "id": Int(p[1]) ?? 0])
        case "table": Engine.shared.ask(["do": "table", "n": Int(p[1]) ?? 0])
        default: Engine.shared.run("Layout(Space)")
        }
        Engine.shared.canvas?.focus()
    }
}

// ---- 下の帯 ----

struct StatusBar: View {
    let model: Model
    var body: some View {
        HStack(spacing: 14) {
            if !model.trouble.isEmpty { Text(model.trouble).foregroundStyle(.red) }
            if let j = model.job {
                Text(j.text + (j.part.map { "　\(Int(($0 * 100).rounded()))%" } ?? "")).fixedSize()
                if let p = j.part { ProgressView(value: p).frame(width: 140).accessibilityLabel("読み込みの進み具合") } else { ProgressView() }
                Button("中止") { Engine.shared.ask(["do": "cancel"]) }.controlSize(.mini)
            } else { Text(model.notice.isEmpty ? model.hint : model.notice).foregroundStyle(model.notice.isEmpty ? Color.primary : Color.accentColor).lineLimit(1).truncationMode(.tail) }
            Spacer(minLength: 12)
            if !model.chosen.isEmpty { Text(model.chosen).fixedSize() }
            if !model.rendering.isEmpty, model.layout != "Render" { Text(model.rendering + model.left).fixedSize() }
            Text("\(model.levelName)　\(model.parts)　\(model.meter)").foregroundStyle(.secondary).fixedSize()
        }
        .monospacedDigit().controlSize(.small).padding(.horizontal, 12).frame(height: 24)
    }
}
