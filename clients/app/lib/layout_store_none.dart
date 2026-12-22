import 'layout_store.dart';

/// Nothing outlives the process off the web yet.
LayoutStore lasting() => MemoryLayoutStore();
