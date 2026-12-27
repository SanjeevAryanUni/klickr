//! Pure-Rust parsers for read-only Linux microphone capture detection.
//!
//! Supports both:
//! - ALSA kernel status files (`/proc/asound/card*/pcm*c/sub*/status`)
//! - PipeWire/WirePlumber `wpctl status` tree output

/// Returns `true` when an ALSA PCM directory name represents a capture device (e.g. `pcm0c`).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn is_capture_pcm_dir_name(name: &str) -> bool {
    name.starts_with("pcm")
        && name.ends_with('c')
        && name.len() > 4
        && name[3..name.len() - 1].bytes().all(|b| b.is_ascii_digit())
}

/// Returns `true` if the contents of `/proc/asound/card*/pcm*c/sub*/status` show `state: RUNNING`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn is_alsa_capture_running(status_text: &str) -> bool {
    for line in status_text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("state:") {
            if rest.trim().eq_ignore_ascii_case("RUNNING") {
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AudioSubsection {
    None,
    Sources,
    Streams,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamDirection {
    Unknown,
    Input,
    Output,
}

/// Parses `wpctl status` output to detect an active PipeWire audio capture stream.
///
/// Deliberately ignores idle `Sources:` entries, output/playback streams, `Video`
/// streams, and paused/init capture streams to prevent false-positive auto-mutes.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn is_wpctl_capture_active(output: &str) -> bool {
    let mut in_audio = false;
    let mut subsection = AudioSubsection::None;
    let mut stream_dir = StreamDirection::Unknown;
    let mut pending_stream_active = false;

    for raw_line in output.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Top-level domain headers appear at column 0 without tree prefixes.
        let starts_at_col0 = !raw_line.starts_with(' ')
            && !raw_line.starts_with('\t')
            && !raw_line.starts_with('│')
            && !raw_line.starts_with('├')
            && !raw_line.starts_with('└')
            && !raw_line.starts_with('|')
            && !raw_line.starts_with('`');

        if starts_at_col0 {
            if trimmed == "Audio" {
                in_audio = true;
                subsection = AudioSubsection::None;
                stream_dir = StreamDirection::Unknown;
                pending_stream_active = false;
                continue;
            }
            if in_audio
                && (trimmed == "Video" || trimmed == "Settings" || trimmed.starts_with("PipeWire"))
            {
                in_audio = false;
                subsection = AudioSubsection::None;
                stream_dir = StreamDirection::Unknown;
                pending_stream_active = false;
                continue;
            }
        }

        if !in_audio {
            continue;
        }

        let content = strip_tree_prefix(trimmed);
        if content.is_empty() {
            continue;
        }

        match content {
            "Devices:" | "Sinks:" | "Filters:" => {
                subsection = AudioSubsection::Other;
                stream_dir = StreamDirection::Unknown;
                pending_stream_active = false;
                continue;
            }
            "Sources:" => {
                subsection = AudioSubsection::Sources;
                stream_dir = StreamDirection::Unknown;
                pending_stream_active = false;
                continue;
            }
            "Streams:" => {
                subsection = AudioSubsection::Streams;
                stream_dir = StreamDirection::Unknown;
                pending_stream_active = false;
                continue;
            }
            _ => {}
        }

        // Never treat idle microphone nodes listed under `Sources:` as active capture.
        if subsection != AudioSubsection::Streams {
            continue;
        }

        if content == "Output:" {
            stream_dir = StreamDirection::Output;
            pending_stream_active = false;
            continue;
        }
        if content == "Input:" {
            stream_dir = StreamDirection::Input;
            pending_stream_active = false;
            continue;
        }

        if stream_dir == StreamDirection::Output {
            continue;
        }

        let lower = content.to_ascii_lowercase();
        let line_active = lower.contains("[active]");
        let line_explicit_inactive = lower.contains("[paused]")
            || lower.contains("[init]")
            || lower.contains("[suspended]")
            || lower.contains("[idle]")
            || lower.contains("[error]");
        let is_monitor_port = lower.contains("monitor_") || lower.contains(":monitor_");

        let is_output_port = lower.contains("output_")
            || lower.contains("-> [audio/sink]")
            || lower.contains(":playback_");
        let is_capture_port = lower.contains("input_")
            || lower.contains("<- [audio/source]")
            || lower.contains(":capture_");
        let is_port_line = is_output_port
            || is_capture_port
            || is_monitor_port
            || lower.contains("->")
            || lower.contains("<-")
            || lower.contains(" > ")
            || lower.contains(" < ");

        if stream_dir == StreamDirection::Input {
            if is_port_line {
                if !is_output_port
                    && !is_monitor_port
                    && (line_active || (!line_explicit_inactive && pending_stream_active))
                {
                    return true;
                }
            } else {
                pending_stream_active = line_active;
            }
            continue;
        }

        // Flat WirePlumber `Streams:` layout without explicit `Input:`/`Output:` headers.
        if is_port_line {
            if is_capture_port
                && !is_output_port
                && !is_monitor_port
                && (line_active || (!line_explicit_inactive && pending_stream_active))
            {
                return true;
            }
        } else {
            // New client stream header row inside `Streams:`.
            pending_stream_active = line_active;
        }
    }

    false
}

fn strip_tree_prefix(s: &str) -> &str {
    s.trim_start_matches(|c: char| {
        matches!(
            c,
            '│' | '├' | '└' | '╰' | '─' | '|' | '`' | '-' | '*' | ' ' | '\t'
        )
    })
    .trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_capture_pcm_dir_names() {
        assert!(is_capture_pcm_dir_name("pcm0c"));
        assert!(is_capture_pcm_dir_name("pcm10c"));
        assert!(!is_capture_pcm_dir_name("pcm0p"));
        assert!(!is_capture_pcm_dir_name("pcmc"));
        assert!(!is_capture_pcm_dir_name("pcmXc"));
        assert!(!is_capture_pcm_dir_name("info"));
    }

    #[test]
    fn parses_alsa_capture_status() {
        let running = "access: RW_INTERLEAVED\nstate: RUNNING\navail: 2048\n";
        assert!(is_alsa_capture_running(running));
        assert!(is_alsa_capture_running("state:\tRUNNING  \n"));
        assert!(!is_alsa_capture_running("closed\n"));
        assert!(!is_alsa_capture_running("state: PREPARED\n"));
        assert!(!is_alsa_capture_running("state: SUSPENDED\n"));
        assert!(!is_alsa_capture_running("state: DRAINING\n"));
        assert!(!is_alsa_capture_running(""));
    }

    #[test]
    fn wpctl_idle_sources_and_audio_playback_do_not_false_positive() {
        let sample = "\
PipeWire 'pipewire-0'
Audio
├─ Devices:
│      36. Built-in Audio                       [alsa]
├─ Sinks:
│   *  50. Built-in Audio Analog Stereo         [vol: 0.54]
├─ Sources:
│   *  55. Built-in Audio Analog Stereo         [vol: 1.00]
│      58. USB Microphone                       [vol: 1.00] [MUTED]
├─ Filters:
└─ Streams:
   ├─ Output:
   │      59. Firefox                           [active] [vol: 0.50]
   │          ╰─ 62. output_FL    -> [Audio/Sink] 50. Built-in Audio Analog Stereo
   │          ╰─ 63. output_FR    -> [Audio/Sink] 50. Built-in Audio Analog Stereo
   └─ Input:
          65. Paused Recorder                   [paused]

Video
└─ Streams:
       80. Webcam                               [active]
           81. input_1 < v4l2:capture_1         [active]
";
        assert!(!is_wpctl_capture_active(sample));
    }

    #[test]
    fn wpctl_detects_nested_input_active_stream() {
        let sample = "\
PipeWire 'pipewire-0'
Audio
├─ Sources:
│   *  55. Built-in Audio Analog Stereo         [vol: 1.00]
└─ Streams:
   ├─ Output:
   │      59. Firefox                           [vol: 0.50]
   └─ Input:
          65. Firefox                           [active]
              ╰─ 67. input_MONO   <- [Audio/Source] 55. Built-in Audio Analog Stereo
";
        assert!(is_wpctl_capture_active(sample));
    }

    #[test]
    fn wpctl_detects_flat_wireplumber_active_capture_only() {
        let active = "\
PipeWire 'pipewire-0'
Audio
├─ Sources:
│   *  55. Built-in Audio Analog Stereo         [vol: 1.00]
└─ Streams:
       62. Spotify
           63. output_FL        > Built-in Audio:playback_FL [active]
           64. output_FR        > Built-in Audio:playback_FR [active]
       70. OBS
           71. input_FL         < Built-in Audio:capture_FL [active]
           72. input_FR         < Built-in Audio:capture_FR [active]
";
        assert!(is_wpctl_capture_active(active));

        let active_on_header = "\
PipeWire 'pipewire-0'
Audio
└─ Streams:
       70. Zoom                                 [active]
           71. input_MONO       < Built-in Audio:capture_MONO
";
        assert!(is_wpctl_capture_active(active_on_header));

        let paused = "\
PipeWire 'pipewire-0'
Audio
└─ Streams:
       70. OBS
           71. input_FL         < Built-in Audio:capture_FL [paused]
           72. monitor_FL       < Built-in Audio:monitor_FL [active]
";
        assert!(!is_wpctl_capture_active(paused));

        let playback_only = "\
PipeWire 'pipewire-0'
Audio
└─ Streams:
       62. klickr                               [active]
           63. output_FL        > Built-in Audio:playback_FL [active]
";
        assert!(!is_wpctl_capture_active(playback_only));

        let monitor_only = "\
PipeWire 'pipewire-0'
Audio
└─ Streams:
       70. pavucontrol                          [active]
           71. input_FL         < Built-in Audio:monitor_FL [active]
";
        assert!(!is_wpctl_capture_active(monitor_only));

        let paused_under_active_header = "\
PipeWire 'pipewire-0'
Audio
└─ Streams:
       70. Zoom                                 [active]
           71. input_MONO       < Built-in Audio:capture_MONO [paused]
";
        assert!(!is_wpctl_capture_active(paused_under_active_header));

        let nested_monitor = "\
PipeWire 'pipewire-0'
Audio
└─ Streams:
       Input:
           70. pavucontrol                      [active]
               71. input_FL     < Built-in Audio:monitor_FL [active]
";
        assert!(!is_wpctl_capture_active(nested_monitor));

        let nested_paused = "\
PipeWire 'pipewire-0'
Audio
└─ Streams:
       Input:
           70. Zoom                             [active]
               71. input_MONO   < Built-in Audio:capture_MONO [paused]
";
        assert!(!is_wpctl_capture_active(nested_paused));
    }

    #[test]
    fn wpctl_handles_ascii_tree_characters() {
        let sample = "\
PipeWire 'pipewire-0'
Audio
`- Streams:
        70. pw-record
            71. input_FL        < alsa_input:capture_FL [active]
";
        assert!(is_wpctl_capture_active(sample));
    }
}
