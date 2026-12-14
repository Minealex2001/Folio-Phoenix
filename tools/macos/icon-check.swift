// Asks macOS for the icon of an app bundle (what Finder and the Dock show, NSWorkspace.icon(forFile:))
// and checks it is Folio's: some of its pixels are the moss green of the leaf (#a9c06a). The generic
// icon macOS shows when it finds none (an empty grey tile on macOS 26+) has none.
//
//   swift tools/macos/icon-check.swift <App.app> <out.png>
//
// Writes the icon, 256×256, to <out.png> for a person to look at, and prints the share of green pixels.
// Exit status 1 when the icon is not Folio's.
import AppKit

let args = CommandLine.arguments
guard args.count == 3 else {
    FileHandle.standardError.write("usage: icon-check.swift <App.app> <out.png>\n".data(using: .utf8)!)
    exit(2)
}
let side = 256
let icon = NSWorkspace.shared.icon(forFile: args[1])
guard let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side, bitsPerSample: 8,
                                 samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                 colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { exit(3) }
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
icon.draw(in: NSRect(x: 0, y: 0, width: side, height: side), from: .zero, operation: .copy, fraction: 1)
NSGraphicsContext.restoreGraphicsState()
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: args[2]))

var green = 0
for y in 0..<side {
    for x in 0..<side {
        guard let c = rep.colorAt(x: x, y: y), c.alphaComponent > 0.9 else { continue }
        let (r, g, b) = (c.redComponent * 255, c.greenComponent * 255, c.blueComponent * 255)
        // #a9c06a = 169, 192, 106, with room for colour management and antialiasing
        if abs(r - 169) < 40 && abs(g - 192) < 40 && abs(b - 106) < 45 && g > r && g > b + 40 { green += 1 }
    }
}
let share = Double(green) / Double(side * side) * 100
print(String(format: "%@: %.2f %% of the icon is the leaf's green", args[1], share))
exit(share >= 1 ? 0 : 1)
