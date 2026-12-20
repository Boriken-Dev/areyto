import 'package:material_ui/material_ui.dart';

import '../strings.dart';

/// `h:mm:ss`, or `m:ss` under an hour.
String clockText(Duration d) {
  final h = d.inHours, m = d.inMinutes % 60, s = d.inSeconds % 60;
  String two(int n) => n.toString().padLeft(2, '0');
  return h > 0 ? '$h:${two(m)}:${two(s)}' : '$m:${two(s)}';
}

/// The transport of a recorded stream: play and pause, the position on its clock and a seek bar.
class TransportBar extends StatelessWidget {
  const TransportBar({
    super.key,
    required this.position,
    this.duration,
    this.playing = false,
    this.onPlayPause,
    this.onSeek,
  });

  final Duration position;
  final Duration? duration;
  final bool playing;
  final VoidCallback? onPlayPause;
  final ValueChanged<Duration>? onSeek;

  @override
  Widget build(BuildContext context) {
    final length = duration;
    return Row(
      children: [
        IconButton(tooltip: strings.play, icon: Icon(playing ? Icons.pause : Icons.play_arrow), onPressed: onPlayPause),
        Text(clockText(position)),
        Expanded(
          child: length == null || length == Duration.zero
              ? const SizedBox()
              : Slider(
                  value: position.inMilliseconds.clamp(0, length.inMilliseconds).toDouble(),
                  max: length.inMilliseconds.toDouble(),
                  onChanged: onSeek == null ? null : (v) => onSeek!(Duration(milliseconds: v.round())),
                ),
        ),
        if (length != null) Text(clockText(length)),
      ],
    );
  }
}

/// The chrome of a live item: a badge, and a way back to now when behind it.
class LiveBar extends StatelessWidget {
  const LiveBar({super.key, this.behind = false, this.onGoLive});

  final bool behind;
  final VoidCallback? onGoLive;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Row(
      children: [
        Container(
          margin: const EdgeInsets.all(8),
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
          decoration: BoxDecoration(color: scheme.error, borderRadius: BorderRadius.circular(4)),
          child: Text(strings.live, style: TextStyle(color: scheme.onError)),
        ),
        const Spacer(),
        if (behind && onGoLive != null) TextButton(onPressed: onGoLive, child: Text(strings.goLive)),
      ],
    );
  }
}
