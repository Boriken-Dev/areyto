import 'package:material_ui/material_ui.dart';

import '../api/models.dart';
import '../language.dart';
import '../strings.dart';

/// The short badges under an item's title (`1080p`, `H.264`, `DTS 7.1`), read by a screen reader as one line.
class MediaBadges extends StatelessWidget {
  const MediaBadges({super.key, required this.badges});

  final List<String> badges;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return Semantics(
      container: true,
      label: strings.mediaBadges(badges),
      child: ExcludeSemantics(
        child: Wrap(
          spacing: 6,
          runSpacing: 6,
          children: [
            for (final b in badges)
              DecoratedBox(
                decoration: BoxDecoration(
                  border: Border.all(color: scheme.outline),
                  borderRadius: BorderRadius.circular(4),
                ),
                child: Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
                  child: Text(b, style: theme.textTheme.labelSmall),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// A byte count as people read it: `1.4 GB`.
String bytesShown(int bytes) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  var size = bytes.toDouble();
  var unit = 0;
  while (size >= 1000 && unit < units.length - 1) {
    size /= 1000;
    unit++;
  }
  return unit == 0 ? '$bytes B' : '${size.toStringAsFixed(size < 10 ? 2 : 1)} ${units[unit]}';
}

/// Bits a second as people read them: `12.3 Mb/s`, `320 kb/s`.
String bitRateShown(int bits) =>
    bits >= 1000000 ? '${(bits / 1000000).toStringAsFixed(1)} Mb/s' : '${(bits / 1000).round()} kb/s';

String _hertz(int rate) {
  final k = rate / 1000;
  return '${k == k.roundToDouble() ? k.round() : k} kHz';
}

String _rate(double fps) => '${fps == fps.roundToDouble() ? fps.round() : fps.toStringAsFixed(3)} fps';

/// An instant as people read it here (`Nov 2, 2026 10:00 AM`), in their own time zone; [text] itself when it is none.
String instantShown(BuildContext context, String text) {
  final at = DateTime.tryParse(text)?.toLocal();
  if (at == null) return text;
  final words = MaterialLocalizations.of(context);
  return '${words.formatShortDate(at)} ${words.formatTimeOfDay(TimeOfDay.fromDateTime(at))}';
}

/// What one track line says, in order, every part the node knows.
List<String> trackParts(MediaTrack t) {
  final codec = t.codecName ?? t.codec;
  return switch (t.kind) {
    MediaTrack.picture => [
      ?codec,
      if (t.width != null && t.height != null)
        '${t.width} × ${t.height}${t.resolution == null ? '' : ' (${t.resolution})'}',
      if (t.profile != null) t.level == null ? t.profile! : '${t.profile}@${t.level}',
      if (t.frameRate != null) _rate(t.frameRate!),
      if (t.bitDepth != null) '${t.bitDepth}-bit',
      if (t.interlaced == true) strings.mediaInterlaced,
      ?t.hdr,
      if (t.bitRate != null) bitRateShown(t.bitRate!),
      ?languageName(t.language),
      ?t.name,
      if (t.isDefault) strings.mediaDefault,
    ],
    MediaTrack.sound => [
      ?languageName(t.language),
      ?codec,
      ?t.layout,
      if (t.sampleRate != null) _hertz(t.sampleRate!),
      if (t.bitDepth != null) '${t.bitDepth}-bit',
      if (t.bitRate != null) bitRateShown(t.bitRate!),
      ?t.name,
      if (t.isDefault) strings.mediaDefault,
    ],
    _ => [
      ?languageName(t.language),
      ?codec,
      ?t.name,
      if (t.forced) strings.mediaForced,
      if (t.isDefault) strings.mediaDefault,
      if (t.external) strings.mediaExternal,
    ],
  };
}

/// An item's Media info: its file, then a line per picture, sound and subtitle track. Side by side
/// on a wide screen, one under another on a phone; each group can be reached with the keyboard and is read whole.
class MediaInfoPart extends StatelessWidget {
  const MediaInfoPart({super.key, required this.media, required this.compact});

  final MediaInfo media;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final file = media.file;
    final groups = <Widget>[
      if (file != null || media.pages != null || media.width != null)
        _Group(
          key: const ValueKey('media-source'),
          title: strings.mediaSource,
          rows: [
            if (file?.library != null) (strings.mediaLibrary, file!.library!),
            if (file != null && file.name.isNotEmpty) (strings.mediaFile, file.name),
            if (file?.folder != null) (strings.mediaFolder, file!.folder!),
            if (file?.formatName != null || file?.format != null)
              (strings.mediaContainer, file!.formatName ?? file.format!),
            if (file?.size != null) (strings.mediaSize, bytesShown(file!.size!)),
            if (file?.modified != null) (strings.mediaModified, instantShown(context, file!.modified!)),
            if (file?.bitRate != null) (strings.mediaBitRate, bitRateShown(file!.bitRate!)),
            if (media.pages != null) (strings.mediaPages, '${media.pages}'),
            if (media.width != null && media.height != null)
              (strings.mediaDimensions, '${media.width} × ${media.height}'),
          ],
        ),
      for (final (key, title, tracks) in [
        ('media-video', strings.mediaVideo, media.video),
        ('media-audio', strings.mediaAudio, media.audio),
        ('media-subtitles', strings.mediaSubtitles, media.subtitles),
      ])
        if (tracks.isNotEmpty)
          _Group(
            key: ValueKey(key),
            title: title,
            rows: [
              for (var i = 0; i < tracks.length; i++)
                (tracks.length > 1 ? '${i + 1}' : '', trackParts(tracks[i]).join(' · ')),
            ],
          ),
    ];
    if (compact) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [for (final g in groups) Padding(padding: const EdgeInsets.only(bottom: 12), child: g)],
      );
    }
    return Wrap(spacing: 16, runSpacing: 16, children: [for (final g in groups) SizedBox(width: 360, child: g)]);
  }
}

class _Group extends StatelessWidget {
  const _Group({super.key, required this.title, required this.rows});

  final String title;
  final List<(String, String)> rows;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final label = [title, for (final (k, v) in rows) k.isEmpty ? v : '$k: $v'].join('. ');
    return Focus(
      child: Builder(
        builder: (context) {
          final focused = Focus.of(context).hasFocus;
          return Semantics(
            container: true,
            label: label,
            child: ExcludeSemantics(
              child: DecoratedBox(
                decoration: BoxDecoration(
                  color: scheme.surfaceContainerHigh,
                  borderRadius: BorderRadius.circular(8),
                  border: Border.all(color: focused ? scheme.primary : Colors.transparent, width: 2),
                ),
                child: Padding(
                  padding: const EdgeInsets.all(12),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(title, style: theme.textTheme.titleSmall),
                      const SizedBox(height: 6),
                      for (final (k, v) in rows)
                        Padding(
                          padding: const EdgeInsets.only(top: 2),
                          child: Row(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              if (k.isNotEmpty)
                                SizedBox(
                                  width: k.length <= 2 ? 24 : 96,
                                  child: Text(
                                    k,
                                    style: theme.textTheme.bodySmall?.copyWith(color: scheme.onSurfaceVariant),
                                  ),
                                ),
                              Expanded(child: Text(v, style: theme.textTheme.bodyMedium)),
                            ],
                          ),
                        ),
                    ],
                  ),
                ),
              ),
            ),
          );
        },
      ),
    );
  }
}
