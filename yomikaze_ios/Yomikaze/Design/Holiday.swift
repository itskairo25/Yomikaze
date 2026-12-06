import SwiftUI
import UIKit

// the christmas look: falling snow, a festive glow, a red accent and an app icon with a santa hat.
// it turns itself on the first time the app opens in the season and back off after it
enum Holiday {
    static let themeKey = "holidayTheme"
    // set once the season's choice was made, so turning it off sticks
    static let seasonKey = "holidaySeason"
    // the accent in use before the theme switched to red
    static let previousAccentKey = "holidayPreviousAccent"
    static let accentID = "christmas"
    // the christmas icon is the main icon this season, this is the usual one
    static let classicIconName = "AppIconClassic"
    static let red = Color(red: 0.90, green: 0.20, blue: 0.27)
    static let green = Color(red: 0.13, green: 0.55, blue: 0.34)

    // december and the first week of january
    static var inSeason: Bool {
        let parts = Calendar.current.dateComponents([.month, .day], from: Date())
        return parts.month == 12 || (parts.month == 1 && (parts.day ?? 1) <= 6)
    }

    // "2026" for december 2026 and january 2027 alike
    private static var seasonID: String {
        let parts = Calendar.current.dateComponents([.year, .month], from: Date())
        let year = (parts.year ?? 0) - (parts.month == 1 ? 1 : 0)
        return "\(year)"
    }

    static var isOn: Bool {
        UserDefaults.standard.bool(forKey: themeKey)
    }

    // at launch: on for a new season, off once it's over
    static func applySeason() {
        let defaults = UserDefaults.standard
        if inSeason {
            if defaults.string(forKey: seasonKey) != seasonID {
                defaults.set(seasonID, forKey: seasonKey)
                setTheme(true)
            }
        } else if isOn {
            setTheme(false)
        }
    }

    // the snow and the red accent together; turning it off brings the old accent back
    static func setTheme(_ on: Bool) {
        let defaults = UserDefaults.standard
        let accent = defaults.string(forKey: SettingsKey.accent) ?? AccentChoice.yoru.rawValue
        if on {
            if accent != accentID {
                defaults.set(accent, forKey: previousAccentKey)
            }
            defaults.set(accentID, forKey: SettingsKey.accent)
        } else if accent == accentID {
            defaults.set(defaults.string(forKey: previousAccentKey) ?? AccentChoice.yoru.rawValue, forKey: SettingsKey.accent)
        }
        defaults.set(on, forKey: themeKey)
    }

    @MainActor
    static var usesIcon: Bool {
        UIApplication.shared.alternateIconName != classicIconName
    }

    @MainActor
    static func setIcon(_ on: Bool) async {
        guard UIApplication.shared.supportsAlternateIcons, usesIcon != on else { return }
        do {
            try await UIApplication.shared.setAlternateIconName(on ? nil : classicIconName)
        } catch {
            AppLog.error("couldn't change the app icon: \(error.localizedDescription)")
        }
    }
}

// snow drifting down behind the content, done by core animation so it costs swiftui nothing
struct SnowfallView: UIViewRepresentable {
    // white flakes on dark screens, soft blue-gray ones on light screens
    var dark = true

    func makeUIView(context: Context) -> SnowfallUIView {
        SnowfallUIView()
    }

    func updateUIView(_ view: SnowfallUIView, context: Context) {
        view.setDark(dark)
    }
}

final class SnowfallUIView: UIView {
    private let emitter = CAEmitterLayer()
    private var dark = true

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        backgroundColor = .clear
        emitter.emitterShape = .line
        emitter.renderMode = .unordered
        emitter.emitterCells = Self.cells(dark: true)
        // already snowing when the screen appears
        emitter.beginTime = CACurrentMediaTime() - 20
        layer.addSublayer(emitter)
    }

    required init?(coder: NSCoder) {
        nil
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        emitter.frame = bounds
        emitter.emitterPosition = CGPoint(x: bounds.midX, y: -12)
        emitter.emitterSize = CGSize(width: bounds.width * 1.2, height: 1)
    }

    private static let flake: CGImage? = {
        let size = CGSize(width: 24, height: 24)
        let image = UIGraphicsImageRenderer(size: size).image { context in
            let colors = [UIColor.white.cgColor, UIColor.white.withAlphaComponent(0).cgColor] as CFArray
            if let gradient = CGGradient(colorsSpace: CGColorSpaceCreateDeviceRGB(), colors: colors, locations: [0.35, 1]) {
                context.cgContext.drawRadialGradient(gradient, startCenter: CGPoint(x: 12, y: 12), startRadius: 0, endCenter: CGPoint(x: 12, y: 12), endRadius: 12, options: [])
            }
        }
        return image.cgImage
    }()

    func setDark(_ value: Bool) {
        guard value != dark else { return }
        dark = value
        emitter.emitterCells = Self.cells(dark: value)
    }

    private static func cells(dark: Bool) -> [CAEmitterCell] {
        let tint = dark ? UIColor.white : UIColor(red: 0.62, green: 0.70, blue: 0.84, alpha: 1)
        return [
            cell(size: 5.5, birthRate: 1.6, speed: 30, color: tint.withAlphaComponent(0.7)),
            cell(size: 3.2, birthRate: 2.6, speed: 20, color: tint.withAlphaComponent(0.45)),
        ]
    }

    private static func cell(size: CGFloat, birthRate: Float, speed: CGFloat, color: UIColor) -> CAEmitterCell {
        let cell = CAEmitterCell()
        cell.contents = flake
        cell.birthRate = birthRate
        cell.lifetime = 40
        cell.velocity = speed
        cell.velocityRange = speed * 0.4
        cell.yAcceleration = 3
        cell.xAcceleration = 1.5
        cell.emissionLongitude = .pi
        cell.emissionRange = .pi / 7
        cell.scale = size / 24
        cell.scaleRange = size / 24 * 0.4
        cell.alphaRange = 0.25
        cell.color = color.cgColor
        cell.spin = 0.3
        cell.spinRange = 0.6
        return cell
    }
}
