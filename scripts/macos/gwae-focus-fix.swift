import AppKit
import Foundation

let ghosttyBundleID = "com.mitchellh.ghostty"
let verbose = ProcessInfo.processInfo.environment["GWAE_FOCUS_FIX_VERBOSE"] == "1"

var lastRepair = Date.distantPast
let repairLock = NSLock()

func log(_ msg: String) {
    let ts = ISO8601DateFormatter().string(from: Date())
    FileHandle.standardError.write("[\(ts)] \(msg)\n".data(using: .utf8)!)
}

let lastErrLock = NSLock()
var lastErr = ""

@discardableResult
func ghosttyRefocus(gated: Bool = true) -> Bool {
    let gate = gated ? """
    try
        tell application "System Events"
            set front_bid to bundle identifier of first process whose frontmost is true
        end tell
        if front_bid is not "\(ghosttyBundleID)" then return "skip"
    on error
        -- System Events unavailable (TCC denied for this context): the
        -- Swift-side frontmost gate already passed 0-150ms ago, which is
        -- the dominant protection. Proceed rather than silently killing
        -- every repair.
    end try

    """ : ""
    let script = gate + """
    tell application id "\(ghosttyBundleID)" to focus (focused terminal of selected tab of front window)
    """
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
    p.arguments = ["-e", script]
    p.standardOutput = Pipe()
    let errPipe = Pipe()
    p.standardError = errPipe
    do { try p.run() } catch { return false }
    let errData = errPipe.fileHandleForReading.readDataToEndOfFile()
    p.waitUntilExit()
    if p.terminationStatus != 0 {
        let msg = String(data: errData, encoding: .utf8)?
            .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        lastErrLock.lock()
        lastErr = msg
        lastErrLock.unlock()
    }
    return p.terminationStatus == 0
}

func ghosttyIsFrontmost() -> Bool {
    NSWorkspace.shared.frontmostApplication?.bundleIdentifier == ghosttyBundleID
}

func ghosttyOnActiveSpace() -> Bool {
    guard let ghostty = NSRunningApplication.runningApplications(
        withBundleIdentifier: ghosttyBundleID
    ).first else { return false }
    guard let wins = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] else {
        return true
    }
    return wins.contains { win in
        (win[kCGWindowOwnerPID as String] as? Int32) == ghostty.processIdentifier
            && (win[kCGWindowLayer as String] as? Int ?? 1) == 0
    }
}

func activeSpaceIsGhosttyFullscreen() -> Bool? {
    guard let ghostty = NSRunningApplication.runningApplications(
        withBundleIdentifier: ghosttyBundleID
    ).first else { return false }
    guard let wins = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] else { return nil }
    for screen in NSScreen.screens {
        let sw = screen.frame.size.width
        let sh = screen.frame.size.height
        var covered: CGFloat = 0
        for win in wins {
            guard (win[kCGWindowLayer as String] as? Int ?? 1) == 0,
                  (win[kCGWindowOwnerPID as String] as? Int32) == ghostty.processIdentifier,
                  let b = win[kCGWindowBounds as String] as? [String: CGFloat],
                  let w = b["Width"], let h = b["Height"],
                  abs(w - sw) < 2
            else { continue }
            covered += h
        }
        if covered >= sh * 0.9 {
            return true
        }
    }
    return false
}

func repairFocus() {
    repairLock.lock()
    if Date().timeIntervalSince(lastRepair) < 0.5 {
        repairLock.unlock()
        return
    }
    lastRepair = Date()
    repairLock.unlock()

    DispatchQueue.global(qos: .userInitiated).async {
        if verbose { log("ghostty activated -> repair window open") }
        let deadline = Date().addingTimeInterval(1.2)
        while Date() < deadline {
            Thread.sleep(forTimeInterval: 0.15)
            guard ghosttyIsFrontmost() else {
                if verbose { log("stand down: another app is frontmost") }
                return
            }
            guard ghosttyOnActiveSpace() else {
                continue
            }
            Thread.sleep(forTimeInterval: 0.15)
            guard ghosttyIsFrontmost() && ghosttyOnActiveSpace() else {
                if verbose { log("stand down: user moved during settle") }
                return
            }
            if !ghosttyRefocus() {
                lastErrLock.lock()
                let detail = lastErr
                lastErrLock.unlock()
                log("warning: osascript focus failed (\(detail)); -1743 means grant Automation for gwae-focus-fix in System Settings > Privacy & Security > Automation")
            } else if verbose {
                log("focus asserted (single)")
            }
            return
        }
        if verbose { log("repair window closed without assert") }
    }
}

func spaceArrival() {
    repairLock.lock()
    if Date().timeIntervalSince(lastRepair) < 0.5 {
        repairLock.unlock()
        return
    }
    lastRepair = Date()
    repairLock.unlock()

    DispatchQueue.global(qos: .userInitiated).async {
        if verbose { log("space changed -> probing destination") }
        let deadline = Date().addingTimeInterval(1.5)
        var last: Bool? = nil
        while Date() < deadline {
            Thread.sleep(forTimeInterval: 0.15)
            guard let fullscreen = activeSpaceIsGhosttyFullscreen() else {
                if verbose { log("no window list; falling back to gated repair") }
                if ghosttyIsFrontmost() { ghosttyRefocus() }
                return
            }
            if fullscreen && last == true {
                if verbose { log("arrived on ghostty fullscreen space -> taking focus") }
                NSRunningApplication.runningApplications(
                    withBundleIdentifier: ghosttyBundleID
                ).first?.activate()
                if !ghosttyRefocus(gated: false) {
                    lastErrLock.lock()
                    let detail = lastErr
                    lastErrLock.unlock()
                    log("warning: arrival focus failed (\(detail))")
                } else if verbose {
                    log("focus taken on arrival")
                }
                return
            }
            if !fullscreen && last == false {
                if verbose { log("destination is not ghostty's space; inert") }
                return
            }
            last = fullscreen
        }
        if verbose { log("space probe window closed unsettled") }
    }
}

if CommandLine.arguments.contains("--once") {
    Thread.sleep(forTimeInterval: 0.10)
    let ok = ghosttyRefocus() || ghosttyRefocus()
    if !ok {
        log("warning: --once repair failed (\(lastErr)); check Automation permission")
    }
    exit(ok ? 0 : 1)
}

let nc = NSWorkspace.shared.notificationCenter
nc.addObserver(
    forName: NSWorkspace.didActivateApplicationNotification,
    object: nil, queue: .main
) { note in
    guard
        let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication,
        app.bundleIdentifier == ghosttyBundleID
    else { return }
    repairFocus()
}

NSWorkspace.shared.notificationCenter.addObserver(
    forName: NSWorkspace.activeSpaceDidChangeNotification,
    object: nil, queue: .main
) { _ in
    spaceArrival()
}

log("gwae-focus-fix watching ghostty")
NSApplication.shared.setActivationPolicy(.prohibited)  // no Dock icon, never steals focus
NSApplication.shared.run()
