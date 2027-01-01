// 値を打つ欄、材料と仕上げのウィンドウ、検索

import AppKit
import SwiftUI

/// Swift の側で保存する設定
enum Settings {
    /// 外観：auto、light、dark
    static var look: String {
        get { UserDefaults.standard.string(forKey: "look") ?? "auto" }
        set { UserDefaults.standard.set(newValue, forKey: "look") }
    }
    /// 最近開いた建物の場所。新しい順。
    /// 見出しだけに縮めている欄（Panel の名前）
    static var rolled: Set<String> {
        get { Set(UserDefaults.standard.stringArray(forKey: "rolled") ?? []) }
        set { UserDefaults.standard.set(newValue.sorted(), forKey: "rolled") }
    }
    static var recent: [String] {
        get { UserDefaults.standard.stringArray(forKey: "recent") ?? [] }
        set { UserDefaults.standard.set(newValue, forKey: "recent") }
    }
    /// 点に吸着したときに、トラックパッドを振動させるか
    static var haptic: Bool {
        get { UserDefaults.standard.object(forKey: "haptic") as? Bool ?? true }
        set { UserDefaults.standard.set(newValue, forKey: "haptic") }
    }
}

/// 値を打つ欄。数値の欄では、使っている間だけ英数字の入力に切り替え、Enter 1回で確定する。
struct Entry: NSViewRepresentable {
    let text: String
    let placeholder: String
    let numeric: Bool
    let commit: (String) -> Void

    final class Input: NSTextField {
        var numeric = false
        override func becomeFirstResponder() -> Bool {
            let ok = super.becomeFirstResponder()
            // 欄どうしで入力用の部品を共有しているので、名前の欄では元に戻す
            (currentEditor() as? NSTextView)?.inputContext?.allowedInputSourceLocales = numeric ? [NSAllRomanInputSourcesLocaleIdentifier] : nil
            return ok
        }
    }
    final class Coordinator: NSObject, NSTextFieldDelegate {
        var parent: Entry
        init(_ p: Entry) { parent = p }
        func controlTextDidEndEditing(_ n: Notification) {
            guard let f = n.object as? NSTextField, f.stringValue != parent.text, !(f.stringValue.isEmpty && !parent.placeholder.isEmpty) else { return }
            parent.commit(f.stringValue)
        }
    }
    func makeCoordinator() -> Coordinator { Coordinator(self) }
    func makeNSView(context: Context) -> Input {
        let f = Input()
        f.numeric = numeric
        f.delegate = context.coordinator
        f.alignment = numeric ? .right : .left
        f.font = numeric ? .monospacedDigitSystemFont(ofSize: TEXT, weight: .regular) : .systemFont(ofSize: TEXT)
        f.lineBreakMode = .byTruncatingTail
        f.cell?.sendsActionOnEndEditing = false
        return f
    }
    func updateNSView(_ f: Input, context: Context) {
        context.coordinator.parent = self
        f.placeholderString = placeholder
        if f.currentEditor() == nil || context.coordinator.parent.text != f.stringValue && !(f.window?.firstResponder is NSTextView) { f.stringValue = text }
    }
}

/// 材料と仕上げのウィンドウ。取り込んだ材料ごとに、仕上げと色を選び直す。
struct FinishView: View {
    struct Row: Identifiable, Hashable { let id: Int; let name, role: String; let two, tinted, curtain, layered: Bool; let outer, inner: Int; let rgb: [Int]; let joint: [Double] }
    let model: Model
    @State private var rows: [Row] = []
    @State private var list: [(id: Int, name: String, color: Color)] = []
    @State private var selection = false
    @State private var row: Int?
    @State private var inner = false
    @State private var word = ""

    var body: some View {
        HSplitView {
            List(rows, selection: $row) { r in
                VStack(alignment: .leading, spacing: 1) {
                    Text(r.name)
                    Text("\(r.role)　\(name(r.outer))\(r.two && r.inner > 0 ? "／\(name(r.inner))" : "")").foregroundStyle(.secondary)
                }.tag(r.id)
            }.frame(minWidth: 170, idealWidth: 190)
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    if current?.two == true {
                        Picker("面", selection: $inner) { Text(outerName).tag(false); Text(innerName).tag(true) }.pickerStyle(.segmented).labelsHidden().fixedSize()
                    }
                    TextField("仕上げを探す", text: $word).textFieldStyle(.roundedBorder)
                }
                ScrollView {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 132), spacing: 4)], alignment: .leading, spacing: 4) {
                        swatch(0, inner ? "反対の面と同じ" : "材料の色", .clear)
                        ForEach(list.filter { word.isEmpty || $0.name.localizedStandardContains(word) }, id: \.id) { swatch($0.id, $0.name, $0.color) }
                    }
                }
                if let r = current {
                    Divider()
                    HStack(spacing: 12) {
                        Swatch(label: "色", rgb: r.rgb) { set(["rgb": $0]) }.fixedSize()
                        Button("標準の色に戻す") { set(["rgb": []]) }.disabled(!r.tinted)
                        ForEach(Array(r.joint.enumerated()), id: \.offset) { k, v in
                            HStack(spacing: 4) {
                                Text(k == 0 ? "目地の間隔" : "段の間隔").foregroundStyle(.secondary)
                                Entry(text: plain(v), placeholder: "", numeric: true) { if let n = Double($0) { set(["joint": k, "value": n]) } }.frame(width: 56)
                                Text("mm").foregroundStyle(.secondary)
                            }
                        }
                    }.controlSize(.small)
                }
            }.padding(12).frame(minWidth: 300)
        }
        .frame(minWidth: 520, minHeight: 360)
        .onAppear(perform: load)
        .onChange(of: model.form) { load() }
    }
    private var current: Row? { rows.first { $0.id == row } }
    private var outerName: String { current?.role == "壁" ? "外側" : "上面" }
    private var innerName: String { current?.role == "壁" ? "内側" : "下面" }
    private func name(_ n: Int) -> String { list.first { $0.id == n }?.name ?? "材料の色" }
    /// 仕上げの見本のボタン
    private func swatch(_ n: Int, _ name: String, _ color: Color) -> some View {
        let on = current.map { (inner ? $0.inner : $0.outer) == n } ?? false
        return Button {
            set(["inner": inner, "n": n])
        } label: {
            HStack(spacing: 6) {
                Rectangle().fill(color).border(.separator).frame(width: 20, height: 20)
                Text(name).lineLimit(1)
                Spacer(minLength: 0)
            }.padding(4).background(on ? Color.accentColor.opacity(0.22) : .clear).contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityAddTraits(on ? .isSelected : [])
    }
    private func set(_ j: JSON) {
        guard let row else { return }
        Engine.shared.ask(j.merging(["do": "finish", "id": row]) { a, _ in a })
        load()
    }
    /// 材料と仕上げの一覧を読み直す
    private func load() {
        guard let j = Engine.shared.ask(["do": "finishes"]) as? JSON else { return }
        rows = (j["rows"] as? [JSON] ?? []).map { Row(id: $0["id"] as? Int ?? 0, name: $0["name"] as? String ?? "", role: $0["role"] as? String ?? "", two: $0["two"] as? Bool ?? false, tinted: $0["tinted"] as? Bool ?? false, curtain: $0["curtain"] as? Bool ?? false, layered: $0["layered"] as? Bool ?? false, outer: $0["outer"] as? Int ?? 0, inner: $0["inner"] as? Int ?? 0, rgb: $0["rgb"] as? [Int] ?? [0, 0, 0], joint: $0["joint"] as? [Double] ?? []) }
        if list.isEmpty {
            list = (j["finishes"] as? [JSON] ?? []).map {
                let c = $0["rgb"] as? [Int] ?? [0, 0, 0]
                return ($0["id"] as? Int ?? 0, $0["name"] as? String ?? "", Color(rgb: c))
            }
        }
        if !rows.contains(where: { $0.id == row }) { row = rows.first?.id }
    }
}

/// 道具と機能を名前で探す
struct SearchView: View {
    let model: Model
    let done: () -> Void
    @State private var word = ""
    @State private var pick: String?
    @FocusState private var focus: Bool
    var body: some View {
        VStack(spacing: 0) {
            TextField("道具や機能を名前で探す", text: $word).textFieldStyle(.plain).font(.title3).padding(12).focused($focus)
                .onSubmit { go(pick ?? found.first?.id) }
                .onKeyPress(.downArrow) { move(1) }.onKeyPress(.upArrow) { move(-1) }
                .onKeyPress(.escape) { done(); return .handled }
            Divider()
            List(found, selection: $pick) { i in
                HStack { Text(i.name); Spacer(); Text(i.key).foregroundStyle(.secondary) }.contentShape(Rectangle()).onTapGesture { go(i.id) }
            }
        }
        .frame(width: 440, height: 340).onAppear { focus = true }.onChange(of: word) { pick = found.first?.id }
    }
    private var found: [Item] {
        let all = model.tools.map { t in var t = t; t = Item(["id": "Tool(\(t.id))", "name": t.name, "key": t.key, "alias": t.alias]); return t } + model.actions
        return word.isEmpty ? all : all.filter { $0.name.localizedStandardContains(word) || $0.alias.localizedStandardContains(word) }
    }
    private func move(_ n: Int) -> KeyPress.Result {
        let f = found
        guard !f.isEmpty else { return .handled }
        let i = f.firstIndex { $0.id == pick } ?? -1
        pick = f[min(max(i + n, 0), f.count - 1)].id
        return .handled
    }
    private func go(_ id: String?) { done(); if let id { Engine.shared.run(id) } }
}
