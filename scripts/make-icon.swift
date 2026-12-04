#!/usr/bin/env swift
// Draws the Cairn app icon: a stack of stones with a warm light above it.
//
// Rendered with CoreGraphics so the build needs no image tooling beyond the
// toolchain that is already required to compile the Swift bridge.
//
// The shape follows the macOS convention: a squircle inset from the canvas with
// the artwork inside it, not a full-bleed square.

import AppKit
import CoreGraphics
import Foundation

let side: CGFloat = 1024
let scale: CGFloat = 3
let pixels = Int(side * scale)

guard let ctx = CGContext(
    data: nil,
    width: pixels,
    height: pixels,
    bitsPerComponent: 8,
    bytesPerRow: 0,
    space: CGColorSpaceCreateDeviceRGB(),
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
) else {
    fatalError("could not create a bitmap context")
}
ctx.scaleBy(x: scale, y: scale)
ctx.setAllowsAntialiasing(true)
ctx.interpolationQuality = .high

let space = CGColorSpaceCreateDeviceRGB()

// The squircle the icon artwork lives in.
let inset: CGFloat = 104
let iconRect = CGRect(x: inset, y: inset, width: side - inset * 2, height: side - inset * 2)
let corner: CGFloat = 200

let bgPath = CGPath(
    roundedRect: iconRect,
    cornerWidth: corner,
    cornerHeight: corner,
    transform: nil
)

// A soft outer shadow on the squircle itself.
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: -6), blur: 26,
              color: CGColor(red: 0, green: 0, blue: 0, alpha: 0.55))
ctx.addPath(bgPath)
ctx.setFillColor(CGColor(red: 0.06, green: 0.07, blue: 0.09, alpha: 1))
ctx.fillPath()
ctx.restoreGState()


// Background: deep slate, lighter towards the top.
ctx.saveGState()
ctx.addPath(bgPath)
ctx.clip()
let bg = CGGradient(
    colorsSpace: space,
    colors: [
        CGColor(red: 0.13, green: 0.14, blue: 0.18, alpha: 1.0),
        CGColor(red: 0.04, green: 0.05, blue: 0.07, alpha: 1.0),
    ] as CFArray,
    locations: [0.0, 1.0]
)!
ctx.drawLinearGradient(
    bg,
    start: CGPoint(x: 0, y: iconRect.maxY),
    end: CGPoint(x: 0, y: iconRect.minY),
    options: []
)

// The glow above the cairn.
let glow = CGGradient(
    colorsSpace: space,
    colors: [
        CGColor(red: 0.98, green: 0.76, blue: 0.40, alpha: 0.55),
        CGColor(red: 0.95, green: 0.72, blue: 0.36, alpha: 0.0),
    ] as CFArray,
    locations: [0.0, 1.0]
)!
ctx.drawRadialGradient(
    glow,
    startCenter: CGPoint(x: side / 2, y: 790),
    startRadius: 0,
    endCenter: CGPoint(x: side / 2, y: 790),
    endRadius: 250,
    options: []
)

/// An organic pebble: a rounded rectangle whose four corners have different radii,
/// so no two stones read as the same shape.
func pebblePath(width: CGFloat, height: CGFloat, seed: Int) -> CGPath {
    let path = CGMutablePath()
    let hw = width / 2
    let hh = height / 2
    // A small deterministic wobble per stone.
    func radius(_ corner: Int, _ base: CGFloat) -> CGFloat {
        let wobble = CGFloat((seed &* 37 &+ corner &* 91) % 11) * 0.9
        return min(base + wobble, min(hw, hh) * 0.95)
    }
    let r1 = radius(0, height * 0.34)
    let r2 = radius(1, height * 0.34)
    let r3 = radius(2, height * 0.34)
    let r4 = radius(3, height * 0.34)

    path.move(to: CGPoint(x: -hw + r1, y: -hh))
    path.addLine(to: CGPoint(x: hw - r2, y: -hh))
    path.addArc(center: CGPoint(x: hw - r2, y: -hh + r2), radius: r2,
                startAngle: -.pi / 2, endAngle: 0, clockwise: false)
    path.addLine(to: CGPoint(x: hw, y: hh - r3))
    path.addArc(center: CGPoint(x: hw - r3, y: hh - r3), radius: r3,
                startAngle: 0, endAngle: .pi / 2, clockwise: false)
    path.addLine(to: CGPoint(x: -hw + r4, y: hh))
    path.addArc(center: CGPoint(x: -hw + r4, y: hh - r4), radius: r4,
                startAngle: .pi / 2, endAngle: .pi, clockwise: false)
    path.addLine(to: CGPoint(x: -hw, y: -hh + r1))
    path.addArc(center: CGPoint(x: -hw + r1, y: -hh + r1), radius: r1,
                startAngle: .pi, endAngle: 1.5 * .pi, clockwise: false)
    path.closeSubpath()
    return path
}

/// One stone, lit from above by the warm light.
func stone(_ ctx: CGContext, centre: CGPoint, width: CGFloat, height: CGFloat,
           tone: CGFloat, tilt: CGFloat, seed: Int) {
    let path = pebblePath(width: width, height: height, seed: seed)

    ctx.saveGState()
    ctx.translateBy(x: centre.x, y: centre.y)
    ctx.rotate(by: tilt)

    // Contact shadow underneath.
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -10), blur: 22,
                  color: CGColor(red: 0, green: 0, blue: 0, alpha: 0.55))
    ctx.setFillColor(CGColor(red: 0, green: 0, blue: 0, alpha: 1))
    ctx.addPath(path)
    ctx.fillPath()
    ctx.restoreGState()

    // The stone itself: lit on top, shadowed underneath.
    ctx.saveGState()
    ctx.addPath(path)
    ctx.clip()
    let fill = CGGradient(
        colorsSpace: space,
        colors: [
            CGColor(red: 0.56 + tone, green: 0.56 + tone, blue: 0.60 + tone, alpha: 1.0),
            CGColor(red: 0.29 + tone, green: 0.29 + tone, blue: 0.34 + tone, alpha: 1.0),
            CGColor(red: 0.17 + tone, green: 0.17 + tone, blue: 0.21 + tone, alpha: 1.0),
        ] as CFArray,
        locations: [0.0, 0.55, 1.0]
    )!
    ctx.drawLinearGradient(
        fill,
        start: CGPoint(x: 0, y: height / 2),
        end: CGPoint(x: 0, y: -height / 2),
        options: []
    )

    // A warm highlight along the top edge.
    let rim = CGGradient(
        colorsSpace: space,
        colors: [
            CGColor(red: 1.0, green: 0.86, blue: 0.60, alpha: 0.75),
            CGColor(red: 1.0, green: 0.80, blue: 0.45, alpha: 0.0),
        ] as CFArray,
        locations: [0.0, 1.0]
    )!
    ctx.drawLinearGradient(
        rim,
        start: CGPoint(x: 0, y: height / 2),
        end: CGPoint(x: 0, y: height / 2 - 22),
        options: []
    )
    ctx.restoreGState()

    // A fine edge so the stone separates from the one below it.
    ctx.addPath(path)
    ctx.setStrokeColor(CGColor(red: 0.98, green: 0.75, blue: 0.42, alpha: 0.30))
    ctx.setLineWidth(3)
    ctx.strokePath()

    ctx.restoreGState()
}

// The cairn: five stones, narrowing toward the light.
let cx = side / 2
stone(ctx, centre: CGPoint(x: cx, y: 300), width: 372, height: 112,
      tone: -0.06, tilt: -0.012, seed: 3)
stone(ctx, centre: CGPoint(x: cx + 10, y: 412), width: 322, height: 102,
      tone: -0.02, tilt: 0.016, seed: 11)
stone(ctx, centre: CGPoint(x: cx - 12, y: 516), width: 272, height: 94,
      tone: 0.02, tilt: -0.018, seed: 23)
stone(ctx, centre: CGPoint(x: cx + 7, y: 610), width: 214, height: 84,
      tone: 0.05, tilt: 0.014, seed: 41)
stone(ctx, centre: CGPoint(x: cx - 3, y: 694), width: 152, height: 74,
      tone: 0.09, tilt: -0.01, seed: 57)

// The light itself.
let light = CGGradient(
    colorsSpace: space,
    colors: [
        CGColor(red: 1.0, green: 0.95, blue: 0.82, alpha: 1.0),
        CGColor(red: 0.98, green: 0.78, blue: 0.42, alpha: 0.85),
        CGColor(red: 0.95, green: 0.72, blue: 0.36, alpha: 0.0),
    ] as CFArray,
    locations: [0.0, 0.32, 1.0]
)!
ctx.drawRadialGradient(
    light,
    startCenter: CGPoint(x: cx, y: 786),
    startRadius: 0,
    endCenter: CGPoint(x: cx, y: 786),
    endRadius: 72,
    options: []
)

// A soft ground shadow so the cairn sits on something.
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: 0), blur: 40,
              color: CGColor(red: 0, green: 0, blue: 0, alpha: 0.6))
ctx.setFillColor(CGColor(red: 0, green: 0, blue: 0, alpha: 0.5))
ctx.fillEllipse(in: CGRect(x: cx - 200, y: 224, width: 400, height: 52))
ctx.restoreGState()

ctx.restoreGState() // end the squircle clip

// Write the PNG.
guard let image = ctx.makeImage() else { fatalError("could not render the icon") }
let rep = NSBitmapImageRep(cgImage: image)
guard let data = rep.representation(using: .png, properties: [:]) else {
    fatalError("could not encode the icon")
}
let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "icon.png"
try data.write(to: URL(fileURLWithPath: out))
print("wrote \(out)")
