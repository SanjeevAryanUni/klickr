import Foundation

public struct SoundPackManifestSounds: Codable, Hashable, Sendable {
    public let press: [String: [String]]
    public let release: [String: [String]]?

    public init(press: [String: [String]], release: [String: [String]]? = nil) {
        self.press = press
        self.release = release
    }
}

public struct SoundPack: Identifiable, Codable, Hashable, Sendable {
    public let schemaVersion: Int?
    public let id: String
    public let name: String
    public let type: String
    public let description: String
    public let author: String
    public let license: String?
    public let sourceURL: String?
    public let keyGroups: [String]
    public let sounds: SoundPackManifestSounds?

    public var directoryURL: URL? = nil
    public var isCustom: Bool = false

    enum CodingKeys: String, CodingKey {
        case schemaVersion
        case id
        case name
        case type
        case description
        case author
        case license
        case sourceURL
        case keyGroups
        case sounds
    }

    public init(
        schemaVersion: Int? = 2,
        id: String,
        name: String,
        type: String,
        description: String,
        author: String,
        license: String? = nil,
        sourceURL: String? = nil,
        keyGroups: [String],
        sounds: SoundPackManifestSounds? = nil,
        directoryURL: URL? = nil,
        isCustom: Bool = false
    ) {
        self.schemaVersion = schemaVersion
        self.id = id
        self.name = name
        self.type = type
        self.description = description
        self.author = author
        self.license = license
        self.sourceURL = sourceURL
        self.keyGroups = keyGroups
        self.sounds = sounds
        self.directoryURL = directoryURL
        self.isCustom = isCustom
    }

    public var hasReleaseSounds: Bool {
        if directoryURL != nil {
            return KeyGroup.allCases.contains { !soundURLs(for: $0, phase: .release).isEmpty }
        }
        guard let release = sounds?.release else { return false }
        return release.values.contains { list in
            list.contains { SoundPack.isSafeRelativePath($0) }
        }
    }

    public func soundURLs(for group: KeyGroup, phase: KeyPhase) -> [URL] {
        guard let dir = directoryURL else { return [] }

        if let sounds = sounds {
            let mapping = (phase == .press) ? sounds.press : sounds.release
            guard let mapping else { return [] }

            let candidateKeys = Self.lookupKeys(for: group, phase: phase)
            for key in candidateKeys {
                guard let relativePaths = mapping[key], !relativePaths.isEmpty else { continue }
                let resolved = relativePaths.compactMap {
                    Self.resolveSafeURL(relativePath: $0, in: dir)
                }
                if !resolved.isEmpty {
                    return resolved
                }
            }
            return []
        }

        return legacySoundURLs(for: group, phase: phase, in: dir)
    }

    // MARK: - Path Safety Helpers

    /// Performs lexical validation on a manifest-supplied relative path before filesystem access.
    public static func isSafeRelativePath(_ relativePath: String) -> Bool {
        guard !relativePath.isEmpty, relativePath != "." else { return false }
        if relativePath.contains("\0") || relativePath.contains("\\") {
            return false
        }
        if relativePath.hasPrefix("/") || relativePath.hasPrefix("~") {
            return false
        }
        if relativePath.contains(":") {
            // Reject URL schemes like file:// or drive-like prefixes.
            return false
        }
        let components = relativePath.split(separator: "/", omittingEmptySubsequences: false)
        guard !components.isEmpty else { return false }
        for component in components {
            if component.isEmpty || component == ".." {
                return false
            }
        }
        return true
    }

    /// Resolves a relative path strictly inside `directoryURL`, rejecting traversal and escaping symlinks.
    public static func resolveSafeURL(relativePath: String, in directoryURL: URL) -> URL? {
        guard isSafeRelativePath(relativePath) else { return nil }

        let baseResolved = directoryURL.resolvingSymlinksInPath().standardizedFileURL
        let basePrefix = baseResolved.path.hasSuffix("/") ? baseResolved.path : baseResolved.path + "/"

        let candidate = baseResolved.appendingPathComponent(relativePath)
        let candidateStandardized = candidate.standardizedFileURL
        guard candidateStandardized.path.hasPrefix(basePrefix) else {
            return nil
        }

        let resolved = candidate.resolvingSymlinksInPath().standardizedFileURL
        guard resolved.path.hasPrefix(basePrefix) else {
            return nil
        }

        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: resolved.path, isDirectory: &isDirectory),
              !isDirectory.boolValue else {
            return nil
        }

        return resolved
    }

    /// Returns whether `candidate` resolves strictly inside `directory`.
    static func isStrictlyInside(_ candidate: URL, directory: URL) -> Bool {
        let baseResolved = directory.resolvingSymlinksInPath().standardizedFileURL
        let basePrefix = baseResolved.path.hasSuffix("/") ? baseResolved.path : baseResolved.path + "/"
        let candidateResolved = candidate.resolvingSymlinksInPath().standardizedFileURL
        return candidateResolved.path.hasPrefix(basePrefix)
    }

    // MARK: - Group Mapping & Legacy Support

    private static func lookupKeys(for group: KeyGroup, phase: KeyPhase) -> [String] {
        switch group {
        case .navigation:
            return [KeyGroup.navigation.rawValue, KeyGroup.modifier.rawValue, KeyGroup.alpha.rawValue]
        case .alpha:
            return [KeyGroup.alpha.rawValue]
        case .modifier, .space, .enter, .backspace:
            // Only fall back to alpha on press; missing release stays silent rather than faking a click.
            return phase == .press
                ? [group.rawValue, KeyGroup.alpha.rawValue]
                : [group.rawValue]
        }
    }

    private func legacySoundURLs(for group: KeyGroup, phase: KeyPhase, in dir: URL) -> [URL] {
        let candidateGroups = Self.lookupKeys(for: group, phase: phase)
        let prefixes = phase == .press ? ["press/", ""] : ["release/"]

        for key in candidateGroups {
            for prefix in prefixes {
                if key == KeyGroup.alpha.rawValue {
                    let variations = (1...5).compactMap { index in
                        Self.resolveSafeURL(relativePath: "\(prefix)alpha_\(index).wav", in: dir)
                    }
                    if !variations.isEmpty {
                        return variations
                    }
                }
                if let single = Self.resolveSafeURL(relativePath: "\(prefix)\(key).wav", in: dir) {
                    return [single]
                }
            }
        }
        return []
    }
}

public final class SoundPackLoader: @unchecked Sendable {
    public static let shared = SoundPackLoader()
    public static let maxManifestBytes: Int64 = 2 * 1024 * 1024

    private init() {}

    public func loadBuiltInPacks() -> [SoundPack] {
        guard let packsURL = findBuiltInPacksDirectory() else {
            return []
        }
        return loadPacks(from: packsURL, isCustom: false)
    }

    func loadPacks(from packsURL: URL, isCustom: Bool) -> [SoundPack] {
        var packs: [SoundPack] = []
        let fm = FileManager.default
        let resolvedRoot = packsURL.resolvingSymlinksInPath().standardizedFileURL

        guard let contents = try? fm.contentsOfDirectory(
            at: resolvedRoot,
            includingPropertiesForKeys: [.isDirectoryKey, .isSymbolicLinkKey],
            options: [.skipsHiddenFiles]
        ) else {
            return []
        }

        let decoder = JSONDecoder()
        for folderURL in contents {
            guard let values = try? folderURL.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey]),
                  values.isDirectory == true,
                  values.isSymbolicLink != true,
                  SoundPack.isStrictlyInside(folderURL, directory: resolvedRoot) else {
                continue
            }

            let manifestURL = folderURL.appendingPathComponent("manifest.json")
            guard let manifestValues = try? manifestURL.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey]),
                  manifestValues.isRegularFile == true,
                  manifestValues.isSymbolicLink != true,
                  (manifestValues.fileSize.map { Int64($0) <= Self.maxManifestBytes } ?? true),
                  let data = try? Data(contentsOf: manifestURL),
                  Int64(data.count) <= Self.maxManifestBytes,
                  var pack = try? decoder.decode(SoundPack.self, from: data) else {
                continue
            }

            pack.directoryURL = folderURL.standardizedFileURL
            pack.isCustom = isCustom
            packs.append(pack)
        }

        return packs.sorted { lhs, rhs in
            let comparison = lhs.name.localizedCaseInsensitiveCompare(rhs.name)
            if comparison != .orderedSame {
                return comparison == .orderedAscending
            }
            return lhs.id < rhs.id
        }
    }

    private func findBuiltInPacksDirectory() -> URL? {
        let fm = FileManager.default
        var candidates: [URL] = []

        if let resourceURL = Bundle.main.resourceURL {
            candidates.append(resourceURL.appendingPathComponent("SoundPacks", isDirectory: true))
            candidates.append(resourceURL.appendingPathComponent("Resources/SoundPacks", isDirectory: true))
            candidates.append(resourceURL.appendingPathComponent("Klickr_KlickrCore.bundle/Contents/Resources/Resources/SoundPacks", isDirectory: true))
            candidates.append(resourceURL.appendingPathComponent("Klickr_KlickrCore.bundle/Contents/Resources/SoundPacks", isDirectory: true))
        }

        let bundleURL = Bundle.main.bundleURL
        candidates.append(bundleURL.appendingPathComponent("Contents/Resources/SoundPacks", isDirectory: true))
        candidates.append(bundleURL.appendingPathComponent("SoundPacks", isDirectory: true))
        candidates.append(bundleURL.appendingPathComponent("Klickr_KlickrCore.bundle/Contents/Resources/Resources/SoundPacks", isDirectory: true))
        candidates.append(bundleURL.appendingPathComponent("Klickr_KlickrCore.bundle/Resources/SoundPacks", isDirectory: true))

        if let executableDir = Bundle.main.executableURL?.deletingLastPathComponent() {
            candidates.append(executableDir.appendingPathComponent("../Resources/SoundPacks", isDirectory: true))
            candidates.append(executableDir.appendingPathComponent("Klickr_KlickrCore.bundle/Contents/Resources/Resources/SoundPacks", isDirectory: true))
            candidates.append(executableDir.appendingPathComponent("Klickr_KlickrCore.bundle/Contents/Resources/SoundPacks", isDirectory: true))
            candidates.append(executableDir.appendingPathComponent("Klickr_KlickrCore.bundle/Resources/SoundPacks", isDirectory: true))
            candidates.append(executableDir.appendingPathComponent("Klickr_KlickrCore.bundle/Resources/Resources/SoundPacks", isDirectory: true))
        }

        #if DEBUG
        let cwd = URL(fileURLWithPath: fm.currentDirectoryPath, isDirectory: true)
        candidates.append(cwd.appendingPathComponent("Sources/KlickrCore/Resources/SoundPacks", isDirectory: true))
        candidates.append(cwd.appendingPathComponent("Klickr/Sources/KlickrCore/Resources/SoundPacks", isDirectory: true))
        #endif

        for candidate in candidates {
            let standardized = candidate.standardizedFileURL
            var isDirectory: ObjCBool = false
            if fm.fileExists(atPath: standardized.path, isDirectory: &isDirectory), isDirectory.boolValue {
                return standardized
            }
        }

        return nil
    }
}
