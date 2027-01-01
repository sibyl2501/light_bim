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

/// 作図面の上に浮かせる欄の、外側のすき間と角の丸み
let GAP: CGFloat = 8
let ROUND: CGFloat = 18
/// ナビゲータとレイヤーの幅
let SIDE: CGFloat = 200

extension View {
    /// 作図面の上に浮かせる、Liquid Glass の欄にする。明るい部材が下に来ても薄い文字を読めるように、背景の色を混ぜる。
    func floating() -> some View {
        let shape = RoundedRectangle(cornerRadius: ROUND, style: .continuous)
        return clipShape(shape).glassEffect(.regular.tint(Color(nsColor: .windowBackgroundColor).opacity(0.4)), in: shape)
    }
}

/// ウィンドウの全体。作図面を敷き、その上に、左の道具か設定、中央のタブ、右のナビゲータとレイヤーを浮かせる。下に帯。
struct RootView: View {
    let model: Model
    private var modeling: Bool { model.modeling }
    private var leading: CGFloat { (side == nil ? ToolPalette.width : SidePage.width) + GAP * 2 }
    private var trailing: CGFloat { modeling || model.navigator ? SIDE + GAP * 2 : 0 }
    /// 平面と3Dで、欄に隠れる幅：左、右、上、下と、欄を開いたときの左、右。縮めた欄は、タブと同じ高さに収まるので数えない。
    private var cover: [CGFloat] {
        let right = model.rolled(.navigator) && model.rolled(.layers)
        return [model.rolled(.tools) ? 0 : leading, right ? 0 : trailing, TabStrip.height + GAP, moving ? MotionBar.height + GAP * 2 : 0, leading, trailing]
    }
    private var moving: Bool { model.motion != nil && ["Space", "Render"].contains(model.layout) }
    var body: some View {
        VStack(spacing: 0) {
            ZStack {
                // 平面と3Dは欄の下まで描く。図面、表、レンダリングは、内容が隠れないように欄を避ける。
                CanvasView(cover: modeling ? cover : Array(repeating: 0, count: 6))
                    .padding(modeling ? EdgeInsets() : around)
                // 表を出している間も作図面は残し、戻ったときにすぐ描けるようにする
                if model.layout == "Tables" { TablePage(model: model).clipShape(.rect(cornerRadius: ROUND, style: .continuous)).padding(around) }
                // GlassEffectContainer でまとめると、ウィンドウ全体を処理するため、視点を動かすときに遅くなる
                panels
            }
            Divider()
            StatusBar(model: model)
        }
        .font(.base)
        .toolbar { bar }
    }
    private var around: EdgeInsets { EdgeInsets(top: TabStrip.height + GAP, leading: leading, bottom: moving ? MotionBar.height + GAP * 2 : GAP, trailing: max(trailing, GAP)) }

    private var panels: some View {
        HStack(alignment: .top, spacing: GAP) {
            VStack(spacing: 0) {
                if let p = side {
                    if modeling { PanelHead(panel: .tools, title: "表示の設定", model: model).frame(width: SidePage.width) }
                    SidePage(page: p, model: model).id(p.name).rolled(model.rolled(.tools))
                } else {
                    let now = model.rolled(.tools) ? model.tool : nil
                    PanelHead(panel: .tools, title: now.map { model.name(of: $0) } ?? "道具", icon: now, model: model).frame(width: ToolPalette.width)
                    ToolPalette(model: model).rolled(model.rolled(.tools))
                }
            }.floating()
            VStack(alignment: .leading, spacing: 0) {
                TabStrip(model: model)
                Spacer(minLength: 0)
                if moving, let m = model.motion {
                    MotionBar(motion: m, busy: model.layout == "Render" && model.work?.busy == true).glassEffect(.regular, in: .capsule)
                }
            }.frame(maxWidth: .infinity, alignment: .leading)
            if modeling || model.navigator { RightPanel(model: model).frame(width: SIDE) }
        }.padding(GAP)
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
            Button("ナビゲータ", systemImage: "sidebar.right") { model.rollRight() }.help(modeling ? "ナビゲータとレイヤーを縮めるか開く　⌥⌘0" : "ナビゲータの表示を切り替える　⌥⌘0")
        }
    }
}

// ---- 縦に縮められる欄 ----

/// 平面と3Dの上に浮かせる欄のうち、見出しだけに縮められるもの
enum Panel: String, CaseIterable { case tools, navigator, layers }

extension View {
    /// 欄の中身を、縮めている間は高さ 0 にする。中身は残すので、開くとスクロールの位置や開閉が元のまま戻る。
    func rolled(_ on: Bool, height: CGFloat? = nil) -> some View {
        frame(height: on ? 0 : height, alignment: .top).clipped().disabled(on).allowsHitTesting(!on).accessibilityHidden(on)
    }
}

/// 欄の見出し。クリックすると、見出しだけを残して縮めるか、元に戻す。平面と3D以外の画面では縮められない。
struct PanelHead<Extra: View>: View {
    let panel: Panel
    let title: String
    var icon: String?
    let model: Model
    @ViewBuilder var extra: Extra
    @State private var over = false
    private var on: Bool { model.rolled(panel) }
    var body: some View {
        HStack(spacing: 0) {
            Button { model.roll([panel]); Engine.shared.canvas?.focus() } label: {
                HStack(spacing: 5) {
                    if model.modeling { Image(systemName: "chevron.down").font(.system(size: 8, weight: .bold)).rotationEffect(.degrees(on ? -90 : 0)).frame(width: 10) }
                    if let icon, ICONS[icon] != nil { ToolIcon(id: icon).stroke(style: StrokeStyle(lineWidth: 1, lineCap: .round, lineJoin: .round)).frame(width: 15, height: 15) }
                    Text(title).fontWeight(.semibold).lineLimit(1)
                    Spacer(minLength: 0)
                }.foregroundStyle(over || icon != nil ? .primary : .secondary).padding(.leading, 11).frame(maxHeight: .infinity).contentShape(.rect)
            }
            .buttonStyle(.plain).disabled(!model.modeling).onHover { over = $0 && model.modeling }
            .help(model.modeling ? "クリックで\(on ? "開く" : "縮める")" : "")
            .accessibilityLabel(title).accessibilityValue(on ? "縮小中" : "展開中")
            if !on { extra.padding(.trailing, 12) }
        }.frame(height: PANEL_HEAD)
    }
}
extension PanelHead where Extra == EmptyView {
    init(panel: Panel, title: String, icon: String? = nil, model: Model) { self.init(panel: panel, title: title, icon: icon, model: model) { EmptyView() } }
}
/// 見出しの高さ。隣のタブの高さに収める。
let PANEL_HEAD: CGFloat = 30

/// 図の一覧とレイヤー。両方を開いている間は、境目をドラッグして高さの割合を変えられる。片方を縮めると、もう片方が広がる。
struct RightPanel: View {
    let model: Model
    @AppStorage("side.split") private var part = 0.58
    /// ドラッグを始めたときの、上の欄の高さ
    @State private var from: CGFloat?
    var body: some View {
        GeometryReader { g in
            let (top, low) = (model.rolled(.navigator), model.rolled(.layers))
            let room = max(g.size.height - PANEL_HEAD * 2 - 1, 0)
            let edge = min(120, room / 2)
            let upper = min(max(room * part, edge), room - edge)
            VStack(spacing: 0) {
                PanelHead(panel: .navigator, title: "ナビゲータ", model: model)
                Navigator(model: model).rolled(top, height: low ? room : upper)
                Divider()
                LayerPane(model: model, rolled: low, height: top ? room : room - upper)
                    .overlay(alignment: .top) {
                        if !top, !low {
                            Color.clear.frame(height: 7).contentShape(.rect).offset(y: -3).pointerStyle(.rowResize)
                                .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .global).onChanged { d in
                                    let start = from ?? upper
                                    from = start
                                    if room > 0 { part = min(max(start + d.translation.height, edge), room - edge) / room }
                                }.onEnded { _ in from = nil })
                                .accessibilityHidden(true)
                        }
                    }
            }.floating()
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

/// 左の道具の一覧
struct ToolPalette: View {
    static let width = ToolTile.size.width * 2 + 18
    let model: Model
    private let columns = Array(repeating: GridItem(.fixed(ToolTile.size.width), spacing: 4), count: 2)
    var body: some View {
        // 全部入る高さなら、欄を道具の数に合わせた高さにする
        ViewThatFits(in: .vertical) {
            list
            ScrollView { list }.scrollIndicators(.never)
        }.frame(width: Self.width)
    }
    private var list: some View {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(TOOLS, id: \.0) { group in
                    if !group.0.isEmpty { Text(group.0).fontWeight(.semibold).foregroundStyle(.secondary).padding(.top, 10).padding(.leading, 6) }
                    LazyVGrid(columns: columns, alignment: .leading, spacing: 4) {
                        ForEach(group.1, id: \.self) { id in ToolTile(id: id, item: model.tools.first { $0.id == id }, on: model.tool == id) }
                    }
                }
            }.padding(.horizontal, 7).padding(.bottom, 8)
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
        /// 右クリックで、この道具で使う符号を選ぶ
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

/// 平面、3D、図面、一覧表、レンダリングの切り替え
struct TabStrip: View {
    static let height: CGFloat = 32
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
        .pickerStyle(.tabs).labelsHidden().fixedSize().frame(height: Self.height)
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
    static let height: CGFloat = 32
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
        .monospacedDigit().controlSize(.small).disabled(busy).padding(.horizontal, 14).frame(height: Self.height)
    }
}

// ---- 右のナビゲータ ----

/// 階、図面、視点、一覧表を選ぶ一覧。行の番号（"level 3" など）は、種類と番号を空白でつないだもの。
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
        .listStyle(.sidebar).scrollContentBackground(.hidden).environment(\.sidebarRowSize, .small)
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

/// 操作の案内、読み込みの進み具合、選んだ部材、部材の数などを出す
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
