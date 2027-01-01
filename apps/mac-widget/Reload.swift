// WidgetKit can only be called from Swift. The app loads this library to say that there is
// something new to show, see src-tauri/src/system_widget.rs.

import WidgetKit

@_cdecl("nio_reload_widgets")
public func reloadWidgets() {
    WidgetCenter.shared.reloadAllTimelines()
}
