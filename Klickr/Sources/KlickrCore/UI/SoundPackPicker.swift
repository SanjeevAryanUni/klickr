import AppKit
import SwiftUI
import UniformTypeIdentifiers

public enum PackFilterCategory: String, CaseIterable, Identifiable {
    case all = "All"
    case clicky = "Clicky"
    case tactile = "Tactile"
    case linear = "Linear"
    case vintage = "Vintage"
    case custom = "Custom"

    public var id: String { rawValue }

    func matches(_ pack: SoundPack) -> Bool {
        switch self {
        case .all:
            return true
        case .custom:
            return pack.isCustom
        case .clicky:
            return pack.type.lowercased().contains("clicky")
        case .tactile:
            let lower = pack.type.lowercased()
            return lower.contains("tactile") || lower.contains("electrostatic") || lower.contains("topre")
        case .linear:
            return pack.type.lowercased().contains("linear")
        case .vintage:
            let lower = pack.type.lowercased()
            let meta = "\(pack.id) \(pack.name) \(pack.description)".lowercased()
            return lower.contains("ibm")
                || lower.contains("spring")
                || lower.contains("buckling")
                || lower.contains("typewriter")
                || lower.contains("vintage")
                || lower.contains("specialty")
                || lower.contains("alps")
                || meta.contains("alps")
                || meta.contains("vintage")
        }
    }
}

public struct SoundPackPicker: View {
    let packs: [SoundPack]
    @Binding var selectedPackId: String
    let onSelect: (SoundPack) -> Void
    var onVolumeZeroPreview: (() -> Void)?

    @ObservedObject private var settings = AppSettings.shared
    @ObservedObject private var packLibrary = PackLibrary.shared
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @FocusState private var isSearchFocused: Bool
    @State private var searchText: String = ""
    @State private var selectedCategory: PackFilterCategory = .all
    @State private var importError: String?
    @State private var importSuccessMessage: String?
    @State private var isImporting = false
    @State private var packPendingDeletion: SoundPack?
    @State private var feedbackWorkItem: DispatchWorkItem?

    public init(
        packs: [SoundPack],
        selectedPackId: Binding<String>,
        onSelect: @escaping (SoundPack) -> Void,
        onVolumeZeroPreview: (() -> Void)? = nil
    ) {
        self.packs = packs
        self._selectedPackId = selectedPackId
        self.onSelect = onSelect
        self.onVolumeZeroPreview = onVolumeZeroPreview
    }

    private var filteredPacks: [SoundPack] {
        let query = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return packs.filter { pack in
            guard selectedCategory.matches(pack) else { return false }
            guard !query.isEmpty else { return true }
            return pack.name.lowercased().contains(query)
                || pack.type.lowercased().contains(query)
                || pack.description.lowercased().contains(query)
                || pack.author.lowercased().contains(query)
        }
    }

    private var hasCustomPacks: Bool {
        packs.contains(where: { $0.isCustom })
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            // Header
            HStack(spacing: 6) {
                Text("SWITCH SOUND PACK")
                    .font(.system(size: 9.5, weight: .bold))
                    .tracking(0.6)
                    .foregroundStyle(.secondary)

                Text("\(filteredPacks.count)")
                    .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                    .padding(.horizontal, 5)
                    .padding(.vertical, 1)
                    .background(Color.secondary.opacity(0.14), in: Capsule())
                    .foregroundStyle(.secondary)

                Spacer()

                Button {
                    revealCustomPacksFolder()
                } label: {
                    Image(systemName: "folder")
                        .font(.system(size: 9.5, weight: .semibold))
                        .padding(.horizontal, 6)
                        .padding(.vertical, 3.5)
                        .background(Color.secondary.opacity(0.12), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                        .foregroundStyle(.primary)
                }
                .buttonStyle(.plain)
                .help("Reveal Custom Packs folder in Finder")
                .accessibilityLabel("Reveal custom packs folder in Finder")

                Button {
                    presentImportPanel()
                } label: {
                    HStack(spacing: 3) {
                        if isImporting {
                            ProgressView()
                                .controlSize(.mini)
                                .scaleEffect(0.75)
                        } else {
                            Image(systemName: "plus")
                                .font(.system(size: 9.5, weight: .bold))
                        }
                        Text(isImporting ? "Importing…" : "Import…")
                            .font(.system(size: 10, weight: .medium))
                    }
                    .padding(.horizontal, 7)
                    .padding(.vertical, 3)
                    .background(Color.secondary.opacity(0.12), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    .foregroundStyle(.primary)
                }
                .buttonStyle(.plain)
                .disabled(isImporting)
                .help("Import a custom sound pack folder containing manifest.json")
                .accessibilityLabel("Import custom sound pack")
            }

            // Inline error / undo / success banner
            if let error = importError {
                HStack(alignment: .top, spacing: 6) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 10))
                        .foregroundStyle(Color.klickrWarningText)
                        .padding(.top, 1)
                    Text(error)
                        .font(.system(size: 10))
                        .foregroundStyle(.primary)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 4)
                    Button {
                        importError = nil
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 9.5, weight: .bold))
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Dismiss import error")
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 6)
                .background(Color.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .stroke(Color.orange.opacity(0.32), lineWidth: 0.75)
                )
            } else if let rollback = packLibrary.pendingRollback {
                HStack(spacing: 6) {
                    Image(systemName: "arrow.uturn.backward.circle.fill")
                        .font(.system(size: 10.5))
                        .foregroundStyle(Color.klickrWarningText)
                    Text("Removed “\(rollback.pack.name)”")
                        .font(.system(size: 10, weight: .medium))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Spacer(minLength: 4)
                    Button("Undo") {
                        undoCustomPackRemoval()
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.mini)
                    .accessibilityLabel("Undo removal of \(rollback.pack.name)")

                    Button {
                        packLibrary.commitPendingRemoval()
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 9.5, weight: .bold))
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Dismiss undo banner")
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .background(Color.orange.opacity(0.11), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .stroke(Color.orange.opacity(0.28), lineWidth: 0.75)
                )
            } else if let success = importSuccessMessage {
                HStack(spacing: 6) {
                    Image(systemName: "checkmark.circle.fill")
                        .font(.system(size: 10))
                        .foregroundStyle(Color.klickrSuccessText)
                    Text(success)
                        .font(.system(size: 10, weight: .medium))
                        .foregroundStyle(.primary)
                    Spacer()
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .background(Color.green.opacity(0.12), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
            }

            // Search bar
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 10.5))
                    .foregroundStyle(.secondary)

                TextField("Search switches…", text: $searchText)
                    .textFieldStyle(.plain)
                    .font(.system(size: 11))
                    .focused($isSearchFocused)
                    .onExitCommand {
                        if !searchText.isEmpty {
                            searchText = ""
                        } else {
                            isSearchFocused = false
                        }
                    }
                    .accessibilityLabel("Search sound packs")

                if !searchText.isEmpty {
                    Button {
                        searchText = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 11))
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Clear search")
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .background(Color(nsColor: .controlBackgroundColor).opacity(0.8), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .stroke(Color.primary.opacity(0.10), lineWidth: 0.75)
            )

            // Category filter chips
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 4) {
                    ForEach(PackFilterCategory.allCases) { category in
                        let isActive = selectedCategory == category
                        let count = packs.filter { category.matches($0) }.count
                        let shouldShow = category != .custom || hasCustomPacks || isActive

                        if shouldShow {
                            Button {
                                if reduceMotion {
                                    selectedCategory = category
                                } else {
                                    withAnimation(.easeOut(duration: 0.14)) {
                                        selectedCategory = category
                                    }
                                }
                            } label: {
                                HStack(spacing: 3) {
                                    Text(category.rawValue)
                                        .font(.system(size: 9.5, weight: isActive ? .semibold : .medium))
                                    if category != .all && count > 0 {
                                        Text("\(count)")
                                            .font(.system(size: 9.5, design: .monospaced))
                                            .opacity(isActive ? 0.85 : 0.65)
                                    }
                                }
                                .padding(.horizontal, 7.5)
                                .padding(.vertical, 3.5)
                                .background(
                                    isActive ? Color.accentColor : Color.secondary.opacity(0.11),
                                    in: Capsule()
                                )
                                .foregroundStyle(isActive ? Color.white : Color.primary.opacity(0.82))
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(isActive ? .isSelected : [])
                        }
                    }
                }
                .padding(.vertical, 1)
            }

            // Pack list
            if filteredPacks.isEmpty {
                VStack(spacing: 6) {
                    Image(systemName: "waveform.slash")
                        .font(.system(size: 16))
                        .foregroundStyle(.secondary)
                    Text("No matching sound packs")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(.secondary)
                    if selectedCategory != .all || !searchText.isEmpty {
                        Button("Clear Filters") {
                            searchText = ""
                            selectedCategory = .all
                        }
                        .buttonStyle(.link)
                        .font(.system(size: 10.5))
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 24)
                .background(Color(nsColor: .controlBackgroundColor).opacity(0.35), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
            } else {
                LazyVStack(spacing: 5) {
                    ForEach(filteredPacks) { pack in
                        SoundPackRow(
                            pack: pack,
                            isSelected: pack.id == selectedPackId,
                            onSelect: {
                                if isSearchFocused {
                                    isSearchFocused = false
                                }
                                selectedPackId = pack.id
                                onSelect(pack)
                                if settings.volume <= 0.001 {
                                    onVolumeZeroPreview?()
                                }
                                SoundEngine.shared.preview(pack: pack)
                            },
                            onPreview: {
                                if settings.volume <= 0.001 {
                                    onVolumeZeroPreview?()
                                }
                                SoundEngine.shared.preview(pack: pack)
                            },
                            onRequestDelete: pack.isCustom ? {
                                packPendingDeletion = pack
                            } : nil
                        )
                    }
                }
            }
        }
        .onDisappear {
            feedbackWorkItem?.cancel()
            feedbackWorkItem = nil
        }
        .alert(
            "Remove Custom Pack?",
            isPresented: Binding(
                get: { packPendingDeletion != nil },
                set: { if !$0 { packPendingDeletion = nil } }
            ),
            presenting: packPendingDeletion
        ) { pack in
            Button("Remove", role: .destructive) {
                removeCustomPack(pack)
            }
            Button("Cancel", role: .cancel) {}
        } message: { pack in
            Text("“\(pack.name)” will be deleted from Klickr’s custom packs folder.")
        }
    }

    private func revealCustomPacksFolder() {
        let dir = PackLibrary.shared.customPacksDirectory
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        NSWorkspace.shared.open(dir)
    }

    @MainActor
    private func presentImportPanel() {
        let panel = NSOpenPanel()
        panel.title = "Import Sound Pack Folder"
        panel.message = "Choose a folder containing a valid Klickr manifest.json and WAV audio files."
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.prompt = "Import"

        var chosenURL: URL?
        let runPanel = {
            NSApp.activate(ignoringOtherApps: true)
            if panel.runModal() == .OK {
                chosenURL = panel.url
            }
        }
        if let appDelegate = AppDelegate.shared {
            appDelegate.withModalPanel(runPanel)
        } else {
            runPanel()
        }
        guard let url = chosenURL else { return }

        isImporting = true
        importError = nil
        importSuccessMessage = nil

        Task.detached(priority: .userInitiated) {
            do {
                let imported = try PackLibrary.shared.importCustomPack(from: url)
                SoundEngine.shared.invalidatePreviewCache(packId: imported.id)
                await MainActor.run {
                    isImporting = false
                    selectedPackId = imported.id
                    onSelect(imported)
                    showTemporarySuccess("Imported “\(imported.name)”")
                    AccessibilityAnnouncer.announce("Imported sound pack \(imported.name)")
                }
            } catch {
                await MainActor.run {
                    isImporting = false
                    importError = error.localizedDescription
                    AccessibilityAnnouncer.announce("Sound pack import failed: \(error.localizedDescription)")
                }
            }
        }
    }

    private func removeCustomPack(_ pack: SoundPack) {
        do {
            let wasSelected = (selectedPackId == pack.id)
            try PackLibrary.shared.beginTimedRemoval(id: pack.id, wasSelected: wasSelected, undoWindow: 5.0)
            SoundEngine.shared.invalidatePreviewCache(packId: pack.id)
            importError = nil
            importSuccessMessage = nil
            if wasSelected, let fallback = PackLibrary.shared.packs.first {
                selectedPackId = fallback.id
                onSelect(fallback)
            }
            AccessibilityAnnouncer.announce("Removed sound pack \(pack.name). Undo available for 5 seconds.")
        } catch {
            importError = error.localizedDescription
            AccessibilityAnnouncer.announce("Failed to remove sound pack: \(error.localizedDescription)")
        }
    }

    private func undoCustomPackRemoval() {
        do {
            guard let restored = try PackLibrary.shared.undoPendingRemoval() else { return }
            SoundEngine.shared.invalidatePreviewCache(packId: restored.pack.id)
            importError = nil
            if restored.wasSelected {
                selectedPackId = restored.pack.id
                onSelect(restored.pack)
            }
            showTemporarySuccess("Restored “\(restored.pack.name)”")
            AccessibilityAnnouncer.announce("Restored sound pack \(restored.pack.name)")
        } catch {
            importError = error.localizedDescription
            AccessibilityAnnouncer.announce("Failed to restore sound pack: \(error.localizedDescription)")
        }
    }

    private func showTemporarySuccess(_ text: String) {
        feedbackWorkItem?.cancel()
        importSuccessMessage = text
        let work = DispatchWorkItem {
            importSuccessMessage = nil
        }
        feedbackWorkItem = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.6, execute: work)
    }
}

private struct SoundPackRow: View {
    let pack: SoundPack
    let isSelected: Bool
    let onSelect: () -> Void
    let onPreview: () -> Void
    let onRequestDelete: (() -> Void)?

    @State private var isHovered = false
    @State private var isPreviewFlashing = false
    @State private var previewResetWork: DispatchWorkItem?

    var body: some View {
        HStack(spacing: 6) {
            // Primary real Button for selection — full keyboard & VoiceOver navigation.
            Button {
                onSelect()
                triggerPreviewFlash()
            } label: {
                HStack(spacing: 9) {
                    ZStack {
                        Circle()
                            .fill(isSelected ? Color.accentColor : Color.secondary.opacity(0.14))
                            .frame(width: 24, height: 24)

                        Image(systemName: isSelected ? "checkmark" : "waveform")
                            .font(.system(size: 10, weight: .bold))
                            .foregroundStyle(isSelected ? Color.white : Color.secondary)
                    }

                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 5) {
                            Text(pack.name)
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(.primary)
                                .lineLimit(1)

                            Text(pack.type)
                                .font(.system(size: 9.5, weight: .bold))
                                .padding(.horizontal, 4.5)
                                .padding(.vertical, 1)
                                .background(typeBadgeColor.opacity(0.15), in: RoundedRectangle(cornerRadius: 3.5, style: .continuous))
                                .foregroundStyle(typeBadgeColor)
                                .lineLimit(1)

                            if pack.isCustom {
                                Text("Custom")
                                    .font(.system(size: 9.5, weight: .bold))
                                    .padding(.horizontal, 4)
                                    .padding(.vertical, 1)
                                    .background(Color.indigo.opacity(0.16), in: RoundedRectangle(cornerRadius: 3.5, style: .continuous))
                                    .foregroundStyle(.indigo)
                            }
                            if pack.hasReleaseSounds {
                                Image(systemName: "arrow.up.arrow.down")
                                    .font(.system(size: 9.5, weight: .semibold))
                                    .foregroundStyle(.secondary.opacity(0.75))
                                    .help("Includes recorded press & release sounds")
                                    .accessibilityHidden(true)
                            }
                        }

                        Text(pack.description)
                            .font(.system(size: 9.5))
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }

                    Spacer(minLength: 2)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(pack.name), \(pack.type)\(pack.hasReleaseSounds ? ", press and release" : "")")
            .accessibilityValue(isSelected ? "Selected" : "Not selected")
            .accessibilityHint("Activates this switch sound pack")

            // Sibling Preview Button (never nested inside outer Button).
            Button {
                onPreview()
                triggerPreviewFlash()
            } label: {
                Image(systemName: isPreviewFlashing ? "speaker.wave.3.fill" : "speaker.wave.2.fill")
                    .font(.system(size: 10))
                    .frame(width: 24, height: 24)
                    .background(
                        isPreviewFlashing ? Color.accentColor.opacity(0.22) : Color.secondary.opacity(0.11),
                        in: RoundedRectangle(cornerRadius: 6, style: .continuous)
                    )
                    .foregroundStyle(isPreviewFlashing ? Color.accentColor : Color.secondary)
            }
            .buttonStyle(.plain)
            .help("Preview \(pack.name) without switching packs")
            .accessibilityLabel("Preview \(pack.name)")

            if let onRequestDelete {
                Button(action: onRequestDelete) {
                    Image(systemName: "trash")
                        .font(.system(size: 9.5))
                        .frame(width: 22, height: 24)
                        .background(Color.red.opacity(0.08), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                        .foregroundStyle(.red.opacity(0.85))
                }
                .buttonStyle(.plain)
                .help("Remove custom sound pack")
                .accessibilityLabel("Remove \(pack.name)")
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .fill(
                    isSelected
                        ? Color.accentColor.opacity(0.11)
                        : (isHovered ? Color.primary.opacity(0.055) : Color(nsColor: .controlBackgroundColor).opacity(0.55))
                )
        )
        .overlay(
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .stroke(
                    isSelected ? Color.accentColor.opacity(0.42) : Color.primary.opacity(0.06),
                    lineWidth: isSelected ? 1.0 : 0.75
                )
        )
        .onHover { hovering in
            isHovered = hovering
        }
        .onDisappear {
            previewResetWork?.cancel()
            previewResetWork = nil
            isPreviewFlashing = false
        }
    }

    private func triggerPreviewFlash() {
        previewResetWork?.cancel()
        isPreviewFlashing = true
        let work = DispatchWorkItem {
            isPreviewFlashing = false
        }
        previewResetWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35, execute: work)
    }

    private var typeBadgeColor: Color {
        let lower = pack.type.lowercased()
        if lower.contains("clicky") { return .blue }
        if lower.contains("tactile") { return Color.klickrWarningText }
        if lower.contains("linear") { return .red }
        if lower.contains("ibm") || lower.contains("spring") || lower.contains("buckling") { return .purple }
        if lower.contains("electrostatic") || lower.contains("topre") { return .teal }
        if lower.contains("typewriter") { return .brown }
        return .indigo
    }
}
