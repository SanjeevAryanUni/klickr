#!/usr/bin/env swift
import AppKit
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

// Generates a crisp macOS squircle AppIcon.icns for Klickr using pure CoreGraphics.
// Usage: swift scripts/generate_app_icon.swift [output_path]

let scriptURL = URL(fileURLWithPath: CommandLine.arguments[0]).standardizedFileURL
let repoRoot = scriptURL.deletingLastPathComponent().deletingLastPathComponent()
let outputURL: URL = {
    if CommandLine.arguments.count > 1 {
        return URL(fileURLWithPath: CommandLine.arguments[1]).standardizedFileURL
    }
    return repoRoot.appendingPathComponent("Klickr/AppIcon.icns")
}()

func srgbColor(_ hex: UInt32, alpha: CGFloat = 1.0) -> CGColor {
    let r = CGFloat((hex >> 16) & 0xFF) / 255.0
    let g = CGFloat((hex >> 8) & 0xFF) / 255.0
    let b = CGFloat(hex & 0xFF) / 255.0
    return CGColor(srgbRed: r, green: g, blue: b, alpha: alpha)
}

func makeContinuousRoundedRectPath(in rect: CGRect, radius: CGFloat) -> CGPath {
    // Authentic Apple macOS icon squircle curve (tighter side flats than naive Bezier bulge).
    let x = rect.minX
    let y = rect.minY
    let w = rect.width
    let h = rect.height
    let r = min(radius, min(w, h) * 0.5)
    let k: CGFloat = r * 1.18
    let c1: CGFloat = r * 0.56
    let c2: CGFloat = r * 0.09

    let path = CGMutablePath()
    path.move(to: CGPoint(x: x + k, y: y))
    path.addLine(to: CGPoint(x: x + w - k, y: y))
    path.addCurve(
        to: CGPoint(x: x + w, y: y + k),
        control1: CGPoint(x: x + w - c1, y: y + c2),
        control2: CGPoint(x: x + w - c2, y: y + c1)
    )
    path.addLine(to: CGPoint(x: x + w, y: y + h - k))
    path.addCurve(
        to: CGPoint(x: x + w - k, y: y + h),
        control1: CGPoint(x: x + w - c2, y: y + h - c1),
        control2: CGPoint(x: x + w - c1, y: y + h - c2)
    )
    path.addLine(to: CGPoint(x: x + k, y: y + h))
    path.addCurve(
        to: CGPoint(x: x, y: y + h - k),
        control1: CGPoint(x: x + c1, y: y + h - c2),
        control2: CGPoint(x: x + c2, y: y + h - c1)
    )
    path.addLine(to: CGPoint(x: x, y: y + k))
    path.addCurve(
        to: CGPoint(x: x + k, y: y),
        control1: CGPoint(x: x + c2, y: y + c1),
        control2: CGPoint(x: x + c1, y: y + c2)
    )
    path.closeSubpath()
    return path
}

func makeRoundedRectPath(in rect: CGRect, radius: CGFloat) -> CGPath {
    CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil)
}

func drawLinearGradient(
    in ctx: CGContext,
    colors: [CGColor],
    locations: [CGFloat],
    start: CGPoint,
    end: CGPoint
) {
    let cs = CGColorSpace(name: CGColorSpace.sRGB)!
    guard let gradient = CGGradient(colorsSpace: cs, colors: colors as CFArray, locations: locations) else {
        return
    }
    ctx.drawLinearGradient(gradient, start: start, end: end, options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
}

func drawRadialGradient(
    in ctx: CGContext,
    colors: [CGColor],
    locations: [CGFloat],
    center: CGPoint,
    startRadius: CGFloat,
    endRadius: CGFloat
) {
    let cs = CGColorSpace(name: CGColorSpace.sRGB)!
    guard let gradient = CGGradient(colorsSpace: cs, colors: colors as CFArray, locations: locations) else {
        return
    }
    ctx.drawRadialGradient(
        gradient,
        startCenter: center,
        startRadius: startRadius,
        endCenter: center,
        endRadius: endRadius,
        options: [.drawsAfterEndLocation]
    )
}

func renderMasterIcon(size: Int = 1024) -> CGImage {
    let cs = CGColorSpace(name: CGColorSpace.sRGB)!
    guard let ctx = CGContext(
        data: nil,
        width: size,
        height: size,
        bitsPerComponent: 8,
        bytesPerRow: 0,
        space: cs,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else {
        fatalError("Failed to create CGContext")
    }

    ctx.setAllowsAntialiasing(true)
    ctx.setShouldAntialias(true)
    ctx.interpolationQuality = .high

    let s = CGFloat(size)
    // Authentic macOS icon grid: 824x824 squircle centered in 1024x1024 canvas
    let inset: CGFloat = s * (100.0 / 1024.0)
    let tileRect = CGRect(x: inset, y: inset, width: s - 2 * inset, height: s - 2 * inset)
    let tilePath = makeContinuousRoundedRectPath(in: tileRect, radius: s * (186.0 / 1024.0))

    // 1. Soft grounded ambient drop shadow
    ctx.saveGState()
    ctx.setShadow(
        offset: CGSize(width: 0, height: -s * 0.018),
        blur: s * 0.036,
        color: srgbColor(0x000000, alpha: 0.42)
    )
    ctx.addPath(tilePath)
    ctx.setFillColor(srgbColor(0x101319))
    ctx.fillPath()
    ctx.restoreGState()

    // 2. Clip inside obsidian anodized aluminum chassis
    ctx.saveGState()
    ctx.addPath(tilePath)
    ctx.clip()

    // Base diagonal obsidian gradient
    drawLinearGradient(
        in: ctx,
        colors: [
            srgbColor(0x282E3B),
            srgbColor(0x171B23),
            srgbColor(0x0C0E13)
        ],
        locations: [0.0, 0.52, 1.0],
        start: CGPoint(x: tileRect.midX, y: tileRect.maxY),
        end: CGPoint(x: tileRect.midX, y: tileRect.minY)
    )

    // Subtle overhead studio softbox sheen
    drawRadialGradient(
        in: ctx,
        colors: [
            srgbColor(0x526487, alpha: 0.34),
            srgbColor(0x2A3549, alpha: 0.12),
            srgbColor(0x0E1117, alpha: 0.0)
        ],
        locations: [0.0, 0.48, 1.0],
        center: CGPoint(x: s * 0.5, y: s * 0.80),
        startRadius: 0,
        endRadius: s * 0.52
    )

    // Subtle south-facing cyan-blue/amber switch underglow cast on the chassis plate
    drawRadialGradient(
        in: ctx,
        colors: [
            srgbColor(0x45B8FF, alpha: 0.28),
            srgbColor(0x2B7DE9, alpha: 0.10),
            srgbColor(0x000000, alpha: 0.0)
        ],
        locations: [0.0, 0.55, 1.0],
        center: CGPoint(x: s * 0.5, y: s * 0.31),
        startRadius: s * 0.02,
        endRadius: s * 0.36
    )

    // Subtle machined plate micro-recess around keycap
    let wellRect = CGRect(x: s * 0.215, y: s * 0.21, width: s * 0.57, height: s * 0.55)
    let wellPath = makeRoundedRectPath(in: wellRect, radius: s * 0.088)
    ctx.saveGState()
    ctx.addPath(wellPath)
    ctx.setFillColor(srgbColor(0x090B0F, alpha: 0.58))
    ctx.fillPath()
    ctx.addPath(wellPath)
    ctx.setStrokeColor(srgbColor(0xFFFFFF, alpha: 0.06))
    ctx.setLineWidth(s * 0.004)
    ctx.strokePath()
    ctx.restoreGState()

    // 3. Delicate acoustic tactile wave arcs flanking the keycap
    let center = CGPoint(x: s * 0.5, y: s * 0.50)
    let arcSpecs: [(radius: CGFloat, lineWidth: CGFloat, alpha: CGFloat)] = [
        (s * 0.305, s * 0.011, 0.44),
        (s * 0.362, s * 0.008, 0.22)
    ]

    for spec in arcSpecs {
        // Left wave
        ctx.saveGState()
        ctx.setLineCap(.round)
        ctx.setLineWidth(spec.lineWidth)
        let leftArc = CGMutablePath()
        leftArc.addArc(center: center, radius: spec.radius, startAngle: .pi * 0.78, endAngle: .pi * 1.22, clockwise: false)
        ctx.addPath(leftArc)
        ctx.replacePathWithStrokedPath()
        ctx.clip()
        drawLinearGradient(
            in: ctx,
            colors: [
                srgbColor(0x88E5FF, alpha: 0.0),
                srgbColor(0x5BCBFF, alpha: spec.alpha),
                srgbColor(0xFFB56B, alpha: spec.alpha * 0.85),
                srgbColor(0xFFB56B, alpha: 0.0)
            ],
            locations: [0.0, 0.32, 0.68, 1.0],
            start: CGPoint(x: s * 0.2, y: s * 0.74),
            end: CGPoint(x: s * 0.2, y: s * 0.26)
        )
        ctx.restoreGState()

        // Right wave
        ctx.saveGState()
        ctx.setLineCap(.round)
        ctx.setLineWidth(spec.lineWidth)
        let rightArc = CGMutablePath()
        rightArc.addArc(center: center, radius: spec.radius, startAngle: -.pi * 0.22, endAngle: .pi * 0.22, clockwise: false)
        ctx.addPath(rightArc)
        ctx.replacePathWithStrokedPath()
        ctx.clip()
        drawLinearGradient(
            in: ctx,
            colors: [
                srgbColor(0x88E5FF, alpha: 0.0),
                srgbColor(0x5BCBFF, alpha: spec.alpha),
                srgbColor(0xFFB56B, alpha: spec.alpha * 0.85),
                srgbColor(0xFFB56B, alpha: 0.0)
            ],
            locations: [0.0, 0.32, 0.68, 1.0],
            start: CGPoint(x: s * 0.8, y: s * 0.74),
            end: CGPoint(x: s * 0.8, y: s * 0.26)
        )
        ctx.restoreGState()
    }

    // 4. Sculpted mechanical keycap — lower skirt (elevated 3D profile)
    let skirtRect = CGRect(x: s * 0.265, y: s * 0.255, width: s * 0.47, height: s * 0.46)
    let skirtPath = makeContinuousRoundedRectPath(in: skirtRect, radius: s * 0.088)

    // Keycap cast shadow into plate well
    ctx.saveGState()
    ctx.setShadow(
        offset: CGSize(width: 0, height: -s * 0.022),
        blur: s * 0.038,
        color: srgbColor(0x000000, alpha: 0.82)
    )
    ctx.addPath(skirtPath)
    ctx.setFillColor(srgbColor(0x1B1F27))
    ctx.fillPath()
    ctx.restoreGState()

    // Soft diffused south-facing switch underglow tucked beneath keycap skirt
    ctx.saveGState()
    let glowBloomRect = CGRect(x: s * 0.30, y: s * 0.240, width: s * 0.40, height: s * 0.036)
    let glowBloomPath = makeRoundedRectPath(in: glowBloomRect, radius: s * 0.018)
    ctx.setShadow(
        offset: CGSize(width: 0, height: -s * 0.008),
        blur: s * 0.032,
        color: srgbColor(0x52C8FF, alpha: 0.72)
    )
    ctx.addPath(glowBloomPath)
    ctx.clip()
    drawLinearGradient(
        in: ctx,
        colors: [
            srgbColor(0x4FCBFF, alpha: 0.0),
            srgbColor(0x63D6FF, alpha: 0.78),
            srgbColor(0xFFB56E, alpha: 0.72),
            srgbColor(0xFF9F5A, alpha: 0.0)
        ],
        locations: [0.0, 0.34, 0.66, 1.0],
        start: CGPoint(x: glowBloomRect.minX, y: glowBloomRect.midY),
        end: CGPoint(x: glowBloomRect.maxX, y: glowBloomRect.midY)
    )
    ctx.restoreGState()

    // Keycap skirt metallic gradient
    ctx.saveGState()
    ctx.addPath(skirtPath)
    ctx.clip()
    drawLinearGradient(
        in: ctx,
        colors: [
            srgbColor(0x3D4454),
            srgbColor(0x252A34),
            srgbColor(0x161921)
        ],
        locations: [0.0, 0.45, 1.0],
        start: CGPoint(x: skirtRect.midX, y: skirtRect.maxY),
        end: CGPoint(x: skirtRect.midX, y: skirtRect.minY)
    )
    // Smooth cylindrical horizontal wall shading (zero center seam)
    drawLinearGradient(
        in: ctx,
        colors: [
            srgbColor(0x000000, alpha: 0.24),
            srgbColor(0x000000, alpha: 0.05),
            srgbColor(0xFFFFFF, alpha: 0.03),
            srgbColor(0x000000, alpha: 0.05),
            srgbColor(0x000000, alpha: 0.24)
        ],
        locations: [0.0, 0.24, 0.5, 0.76, 1.0],
        start: CGPoint(x: skirtRect.minX, y: skirtRect.midY),
        end: CGPoint(x: skirtRect.maxX, y: skirtRect.midY)
    )
    ctx.restoreGState()

    // Delicate reflected underglow rim along the bottom lip of the keycap skirt
    ctx.saveGState()
    ctx.addPath(skirtPath)
    ctx.clip()
    drawRadialGradient(
        in: ctx,
        colors: [
            srgbColor(0x76DAFF, alpha: 0.26),
            srgbColor(0x52B8FF, alpha: 0.0)
        ],
        locations: [0.0, 1.0],
        center: CGPoint(x: s * 0.42, y: skirtRect.minY),
        startRadius: 0,
        endRadius: s * 0.16
    )
    drawRadialGradient(
        in: ctx,
        colors: [
            srgbColor(0xFFB36B, alpha: 0.22),
            srgbColor(0xFF9E4F, alpha: 0.0)
        ],
        locations: [0.0, 1.0],
        center: CGPoint(x: s * 0.58, y: skirtRect.minY),
        startRadius: 0,
        endRadius: s * 0.16
    )
    ctx.restoreGState()

    // Crisp rim outline on skirt
    ctx.saveGState()
    ctx.addPath(skirtPath)
    ctx.setStrokeColor(srgbColor(0xFFFFFF, alpha: 0.10))
    ctx.setLineWidth(s * 0.003)
    ctx.strokePath()
    ctx.restoreGState()

    // 5. Sculpted concave keycap top dish
    let capRect = CGRect(x: s * 0.305, y: s * 0.335, width: s * 0.39, height: s * 0.355)
    let capPath = makeContinuousRoundedRectPath(in: capRect, radius: s * 0.068)

    ctx.saveGState()
    ctx.addPath(capPath)
    ctx.clip()

    // Sculpted dish gradient (light hits lower rim of concave scoop & top bezel subtly)
    drawLinearGradient(
        in: ctx,
        colors: [
            srgbColor(0x475063),
            srgbColor(0x313847),
            srgbColor(0x282E3B),
            srgbColor(0x363E4F)
        ],
        locations: [0.0, 0.38, 0.78, 1.0],
        start: CGPoint(x: capRect.midX, y: capRect.maxY),
        end: CGPoint(x: capRect.midX, y: capRect.minY)
    )

    // Soft tactile spherical scoop depression
    drawRadialGradient(
        in: ctx,
        colors: [
            srgbColor(0x161A23, alpha: 0.48),
            srgbColor(0x202530, alpha: 0.18),
            srgbColor(0x5B6780, alpha: 0.0)
        ],
        locations: [0.0, 0.62, 1.0],
        center: CGPoint(x: capRect.midX, y: capRect.midY + s * 0.008),
        startRadius: 0,
        endRadius: s * 0.195
    )

    // Subtle warm-cool specular catch on top inner lip
    drawRadialGradient(
        in: ctx,
        colors: [
            srgbColor(0x98ACCF, alpha: 0.24),
            srgbColor(0x98ACCF, alpha: 0.0)
        ],
        locations: [0.0, 1.0],
        center: CGPoint(x: capRect.midX, y: capRect.maxY - s * 0.015),
        startRadius: 0,
        endRadius: s * 0.18
    )

    ctx.restoreGState()

    // Specular edge bevel around top dish
    ctx.saveGState()
    ctx.addPath(capPath)
    ctx.setStrokeColor(srgbColor(0xFFFFFF, alpha: 0.20))
    ctx.setLineWidth(s * 0.004)
    ctx.strokePath()
    ctx.restoreGState()

    // 6. Crisp tactile acoustic emblem inside keycap dish (minimalist 5-bar waveform)
    let bars: [(dx: CGFloat, h: CGFloat, color: CGColor)] = [
        (-0.088, 0.046, srgbColor(0x63D2FF, alpha: 0.90)),
        (-0.044, 0.094, srgbColor(0x7FE0FF, alpha: 0.95)),
        ( 0.000, 0.132, srgbColor(0xF5F8FF, alpha: 0.98)),
        ( 0.044, 0.084, srgbColor(0xFFC185, alpha: 0.95)),
        ( 0.088, 0.042, srgbColor(0xFF9F5A, alpha: 0.90))
    ]
    let barWidth = s * 0.021
    let dishCenterY = capRect.midY + s * 0.010

    for bar in bars {
        let bh = s * bar.h
        let rect = CGRect(
            x: capRect.midX + s * bar.dx - barWidth * 0.5,
            y: dishCenterY - bh * 0.5,
            width: barWidth,
            height: bh
        )
        let bp = makeRoundedRectPath(in: rect, radius: barWidth * 0.5)
        ctx.saveGState()
        ctx.setShadow(offset: CGSize(width: 0, height: 0), blur: s * 0.014, color: bar.color.copy(alpha: 0.55)!)
        ctx.addPath(bp)
        ctx.setFillColor(bar.color)
        ctx.fillPath()
        ctx.restoreGState()
    }

    // Subtle homing bar ridge near bottom of dish (real mechanical keycap detail!)
    let homingRect = CGRect(
        x: capRect.midX - s * 0.052,
        y: capRect.minY + s * 0.040,
        width: s * 0.104,
        height: s * 0.010
    )
    let homingPath = makeRoundedRectPath(in: homingRect, radius: s * 0.005)
    ctx.saveGState()
    ctx.addPath(homingPath)
    ctx.setFillColor(srgbColor(0xFFFFFF, alpha: 0.24))
    ctx.fillPath()
    ctx.restoreGState()

    // Inner squircle specular top highlight border
    ctx.saveGState()
    ctx.addPath(tilePath)
    ctx.setLineWidth(s * 0.006)
    ctx.replacePathWithStrokedPath()
    ctx.clip()
    drawLinearGradient(
        in: ctx,
        colors: [
            srgbColor(0xFFFFFF, alpha: 0.34),
            srgbColor(0xFFFFFF, alpha: 0.09),
            srgbColor(0x000000, alpha: 0.28)
        ],
        locations: [0.0, 0.45, 1.0],
        start: CGPoint(x: tileRect.midX, y: tileRect.maxY),
        end: CGPoint(x: tileRect.midX, y: tileRect.minY)
    )
    ctx.restoreGState()

    // End tile clip
    ctx.restoreGState()

    guard let image = ctx.makeImage() else {
        fatalError("Failed to generate master CGImage")
    }
    return image
}

func writePNG(_ image: CGImage, pixelSize: Int, to url: URL) {
    let cs = CGColorSpace(name: CGColorSpace.sRGB)!
    guard let ctx = CGContext(
        data: nil,
        width: pixelSize,
        height: pixelSize,
        bitsPerComponent: 8,
        bytesPerRow: 0,
        space: cs,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else {
        fatalError("Failed to create resize context for \(pixelSize)")
    }
    ctx.interpolationQuality = .high
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: pixelSize, height: pixelSize))
    guard let resized = ctx.makeImage(),
          let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) else {
        fatalError("Failed to create PNG destination for \(url.path)")
    }
    CGImageDestinationAddImage(dest, resized, nil)
    guard CGImageDestinationFinalize(dest) else {
        fatalError("Failed to write PNG to \(url.path)")
    }
}

let master = renderMasterIcon(size: 1024)
let fm = FileManager.default
let tempDir = fm.temporaryDirectory.appendingPathComponent("klickr_icon_\(UUID().uuidString)")
let iconsetURL = tempDir.appendingPathComponent("AppIcon.iconset")

defer {
    try? fm.removeItem(at: tempDir)
}

try fm.createDirectory(at: iconsetURL, withIntermediateDirectories: true)
try fm.createDirectory(at: outputURL.deletingLastPathComponent(), withIntermediateDirectories: true)

let specs: [(name: String, px: Int)] = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024)
]

for spec in specs {
    writePNG(master, pixelSize: spec.px, to: iconsetURL.appendingPathComponent(spec.name))
}

let process = Process()
process.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
process.arguments = ["-c", "icns", iconsetURL.path, "-o", outputURL.path]
try process.run()
process.waitUntilExit()

guard process.terminationStatus == 0 else {
    fputs("iconutil failed with exit code \(process.terminationStatus)\n", stderr)
    exit(process.terminationStatus)
}

let attrs = try fm.attributesOfItem(atPath: outputURL.path)
let bytes = (attrs[.size] as? NSNumber)?.intValue ?? 0
print("Generated \(outputURL.path) (\(bytes) bytes)")
