import AppKit
import Carbon
import SwiftUI

struct AttentionItem: Codable, Identifiable {
    let sessionId: String
    let workUnit: String
    let label: String
    let state: String
    let summary: String?
    let waitingSince: Date

    var id: String { sessionId }

    enum CodingKeys: String, CodingKey {
        case sessionId = "session_id"
        case workUnit = "work_unit"
        case label, state, summary
        case waitingSince = "waiting_since"
    }
}

struct StatusProjection: Codable {
    let actionableCount: Int
    let updatedAt: Date
    let items: [AttentionItem]
    let liveProcesses: [String]

    enum CodingKeys: String, CodingKey {
        case actionableCount = "actionable_count"
        case updatedAt = "updated_at"
        case items
        case liveProcesses = "live_processes"
    }
}

@MainActor
final class StatusModel: ObservableObject {
    static let shared = StatusModel()

    @Published private(set) var projection = StatusProjection(
        actionableCount: 0,
        updatedAt: .distantPast,
        items: []
        , liveProcesses: []
    )
    private var timer: Timer?
    private var cycleIndex = 0

    private init() {
        refresh()
        timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { _ in
            Task { @MainActor in StatusModel.shared.refresh() }
        }
    }

    func refresh() {
        let path = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/Carry/status.json")
        guard let data = try? Data(contentsOf: path) else { return }
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        guard let next = try? decoder.decode(StatusProjection.self, from: data) else { return }
        projection = next
        if cycleIndex >= next.items.count { cycleIndex = 0 }
    }

    func summonHighestPriority() {
        guard !projection.items.isEmpty else {
            launch(sessionId: nil)
            return
        }
        let item = projection.items[cycleIndex % projection.items.count]
        cycleIndex = (cycleIndex + 1) % projection.items.count
        launch(sessionId: item.sessionId)
    }

    func launch(sessionId: String?) {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/open")
        var arguments = ["-a", "Carry"]
        if let sessionId { arguments += ["--args", "--session", sessionId] }
        process.arguments = arguments
        try? process.run()
    }

    func quitCompletely() {
        let alert = NSAlert()
        alert.messageText = "Quit Carry completely?"
        if projection.liveProcesses.isEmpty {
            alert.informativeText = "The session daemon and menu helper will stop."
        } else {
            alert.informativeText = "The following managed processes will stop:\n\n" + projection.liveProcesses.joined(separator: "\n")
        }
        alert.addButton(withTitle: "Quit Completely")
        alert.addButton(withTitle: "Cancel")
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/pkill")
        process.arguments = ["-x", "carryd"]
        try? process.run()
        let ui = Process()
        ui.executableURL = URL(fileURLWithPath: "/usr/bin/pkill")
        ui.arguments = ["-x", "carry"]
        try? ui.run()
        NSApplication.shared.terminate(nil)
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var hotKey: EventHotKeyRef?
    private var eventHandler: EventHandlerRef?

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApplication.shared.setActivationPolicy(.accessory)
        var eventType = EventTypeSpec(
            eventClass: OSType(kEventClassKeyboard),
            eventKind: UInt32(kEventHotKeyPressed)
        )
        let callback: EventHandlerUPP = { _, _, userData in
            guard let userData else { return OSStatus(eventNotHandledErr) }
            let delegate = Unmanaged<AppDelegate>.fromOpaque(userData).takeUnretainedValue()
            delegate.summon()
            return noErr
        }
        InstallEventHandler(
            GetApplicationEventTarget(),
            callback,
            1,
            &eventType,
            Unmanaged.passUnretained(self).toOpaque(),
            &eventHandler
        )
        let identifier = EventHotKeyID(signature: OSType(0x43415259), id: 1) // CARY
        RegisterEventHotKey(
            UInt32(kVK_Space),
            UInt32(cmdKey | shiftKey),
            identifier,
            GetApplicationEventTarget(),
            0,
            &hotKey
        )
    }

    private func summon() {
        Task { @MainActor in StatusModel.shared.summonHighestPriority() }
    }
}

@main
struct CarryMenuApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @StateObject private var model = StatusModel.shared

    var body: some Scene {
        MenuBarExtra {
            if model.projection.items.isEmpty {
                Text("Nothing needs you")
                    .foregroundStyle(.secondary)
            } else {
                ForEach(model.projection.items) { item in
                    Button {
                        model.launch(sessionId: item.sessionId)
                    } label: {
                        VStack(alignment: .leading) {
                            Text("\(item.workUnit) · \(item.label)")
                            Text(item.summary ?? item.state)
                        }
                    }
                }
            }
            Divider()
            Button("Open Carry") { model.launch(sessionId: nil) }
            Button("Quit Completely…") { model.quitCompletely() }
        } label: {
            HStack(spacing: 3) {
                Image(systemName: "eye")
                if model.projection.actionableCount > 0 {
                    Text("\(model.projection.actionableCount)")
                }
            }
        }
        .menuBarExtraStyle(.menu)
    }
}
