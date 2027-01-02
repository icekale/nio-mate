(function () {
  var invoke = window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke;
  if (!invoke) return;
  var nativeFetch = window.fetch.bind(window);
  window.fetch = function (input, init) {
    try {
      var raw = typeof input === "string" ? input : (input && input.url) || "";
      var url = new URL(raw, location.href);
      if (url.origin === location.origin && (url.pathname.indexOf("/api/") === 0 || url.pathname.indexOf("/data/") === 0)) {
        var headers = new Headers((init && init.headers) || (input && input.headers) || undefined);
        headers.set("X-Desktop", "1");
        init = Object.assign({}, init || {}, { headers: headers });
      }
    } catch (e) { /* keep native fetch behavior */ }
    return nativeFetch(input, init);
  };
  var refreshListeners = new Set();

  function refresh() {
    refreshListeners.forEach(function (cb) {
      try { cb(); } catch (e) { console.error(e); }
    });
  }

  function action(name, payload) {
    return invoke("tray_invoke", { action: name, payload: payload === undefined ? null : payload });
  }

  var bridge = {
    close: function () { void action("close"); },
    open: function (page) { void action("open", page || null); },
    refresh: function () { return action("refresh"); },
    checkin: function (account) { return action("checkin", account); },
    welfare: function (account) { return action("welfare", account); },
    selectCar: function (id) { return action("select", id); },
    quit: function () { void action("quit"); },
    resize: function (height) { void action("resize", height); },
    showAll: function (all) { void action("show-all", all); },
    radio: function (command) { void action("radio", command); },
    radioState: function (now) { void action("radio-state", now); },
    systemWidget: function (board) { void action("system-widget", board); },
    radioOpen: function () { void action("radio-open"); },
    widgetSize: function (width, height) { void action("widget-size", [width, height]); },
    widgetDrag: function () { void action("widget-drag"); },
    widgetMenu: function (shows, sizes) { void action("widget-menu", [shows, sizes || []]); },
    widgetShow: function (id) { void action("widget-show", id); },
    onRefresh: function (cb) {
      refreshListeners.add(cb);
      return function () { refreshListeners.delete(cb); };
    }
  };
  Object.defineProperty(window, "nioTray", { value: bridge, configurable: true });
  // The app calls this when there is something new.
  window.nioTrayRefresh = refresh;
})();
