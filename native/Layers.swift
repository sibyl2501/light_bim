// 右の下半分のレイヤー：部材の分類と符号ごとに表示を切り替える。

import AppKit
import SwiftUI

/// レイヤーの1行：部材の分類か、その中の符号
struct Layer: Identifiable, Equatable {
    let id: String
    let name: String
    let count: Int
    let on: Bool
    /// Rust に渡す指定（分類か符号の番号）
    let role: Int?
    let type: Int?
    var parts: [Layer] = []

    /// 中の符号を一部だけ隠しているか
    var partly: Bool { on && parts.contains { !$0.on } }

    /// Rust から受け取った一覧を、分類の中に符号を入れた形に直す
    static func list(_ j: Any?) -> [Layer] {
        (j as? [JSON] ?? []).map { r in
            let role = r["role"] as? Int ?? 0
            let types = (r["types"] as? [JSON] ?? []).map { t in
                let id = t["id"] as? Int ?? 0
                return Layer(id: "t\(id)", name: t["name"] as? String ?? "", count: t["count"] as? Int ?? 0, on: t["on"] as? Bool ?? true, role: nil, type: id)
            }
            return Layer(id: "r\(role)", name: r["name"] as? String ?? "", count: r["count"] as? Int ?? 0, on: r["on"] as? Bool ?? true, role: role, type: nil, parts: types)
        }
    }
}

/// レイヤーの一覧
struct LayerPane: View {
    let model: Model
    @State private var layers: [Layer] = []
    @State private var open: Set<String> = []
    /// マウスを重ねている行
    @State private var over: String?

    /// 一覧を作り直す目印
    private struct Key: Equatable { let edits, hidden: Int; let veiled: [Int]; let path: String }
    private var key: Key { Key(edits: model.edits, hidden: model.hidden, veiled: model.veiled, path: model.path) }
    private var all: Bool { layers.allSatisfy { $0.on && !$0.partly } }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text("レイヤー").fontWeight(.semibold).foregroundStyle(.secondary)
                Spacer()
                // すべて表示しているときは、すべて隠すボタンに変わる
                Button(all ? "すべて非表示" : "すべて表示") { send(["do": all ? "layers.none" : "layers.all"]) }.controlSize(.small).buttonStyle(.borderless).disabled(layers.isEmpty)
            }.padding(.horizontal, 12).frame(height: 26)
            Divider()
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(layers) { l in
                        row(l, shown: true)
                        if open.contains(l.id) { ForEach(l.parts) { row($0, shown: l.on) } }
                    }
                }.padding(.vertical, 4)
            }
        }
        .onAppear(perform: load)
        .onChange(of: key) { load() }
    }

    /// 1行。shown は、上の分類が表示されているか。
    private func row(_ l: Layer, shown: Bool) -> some View {
        HStack(spacing: 4) {
            if l.role != nil {
                Button { if !open.insert(l.id).inserted { open.remove(l.id) } } label: {
                    Image(systemName: "chevron.right").font(.system(size: 8, weight: .bold)).rotationEffect(.degrees(open.contains(l.id) ? 90 : 0)).frame(width: 14, height: 22).contentShape(.rect)
                }.buttonStyle(.plain).foregroundStyle(.secondary).accessibilityLabel("\(l.name)の符号を\(open.contains(l.id) ? "閉じる" : "開く")")
            } else {
                Color.clear.frame(width: 26, height: 22)
            }
            Text(l.name).lineLimit(1).truncationMode(.middle).foregroundStyle(l.on && shown ? .primary : .tertiary)
            Spacer(minLength: 2)
            Text("\(l.count)").monospacedDigit().foregroundStyle(.tertiary)
            Button { toggle(l, solo: NSEvent.modifierFlags.contains(.option)) } label: {
                Image(systemName: l.on ? "eye" : "eye.slash").frame(width: 24, height: 22).contentShape(.rect)
            }
            .buttonStyle(.plain).foregroundStyle(l.on && shown && !l.partly ? AnyShapeStyle(.secondary) : AnyShapeStyle(.tertiary))
            .help("\(l.on ? "隠す" : "表示する")　⌥を押しながらクリックすると、これだけを表示")
            .accessibilityLabel("\(l.name)の表示").accessibilityValue(l.on ? (l.partly ? "一部を表示" : "表示") : "非表示")
        }
        .padding(.horizontal, 2)
        .background(over == l.id ? Color.hover : .clear, in: .rect(cornerRadius: 6, style: .continuous))
        .padding(.horizontal, 4).contentShape(.rect)
        .onHover { on in if on { over = l.id } else if over == l.id { over = nil } }
        .contextMenu {
            Button(l.on ? "隠す" : "表示する") { toggle(l, solo: false) }
            Button("これだけを表示") { toggle(l, solo: true) }
            Button("すべて表示") { send(["do": "layers.all"]) }.disabled(all)
            Button("すべて非表示") { send(["do": "layers.none"]) }
            Divider()
            Button("この部材をすべて選択") { send(target(l, ["do": "pick"])) }.disabled(!l.on || !shown)
        }
    }

    private func target(_ l: Layer, _ j: JSON) -> JSON {
        var j = j
        if let r = l.role { j["role"] = r }
        if let t = l.type { j["type"] = t }
        return j
    }
    private func toggle(_ l: Layer, solo: Bool) { send(target(l, ["do": "layer", "on": !l.on, "solo": solo])) }
    private func send(_ j: JSON) {
        Engine.shared.ask(j)
        Engine.shared.canvas?.focus()
    }
    private func load() {
        let next = Layer.list(Engine.shared.ask(["do": "layers"]))
        if next != layers { layers = next }
    }
}
