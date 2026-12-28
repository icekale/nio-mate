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
  var commandListeners = new Set();
  var dataListeners = new Set();

  function poll() {
    invoke("bridge_poll")
      .then(function (events) {
        (events || []).forEach(function (event) {
          if (!event) return;
          if (event.type === "command" && event.payload) {
            commandListeners.forEach(function (cb) {
              try { cb(event.payload.command, event.payload.selection); } catch (e) { console.error(e); }
            });
          } else if (event.type === "dataUpdated") {
            dataListeners.forEach(function (cb) {
              try { cb(); } catch (e) { console.error(e); }
            });
          }
        });
      })
      .catch(function () {})
      .then(function () { setTimeout(poll, 300); });
  }

  var bridge = {
    onCommand: function (cb) {
      commandListeners.add(cb);
      return function () { commandListeners.delete(cb); };
    },
    onDataUpdated: function (cb) {
      dataListeners.add(cb);
      return function () { dataListeners.delete(cb); };
    },
    status: function () { return invoke("account_status"); },
    login: function () { return invoke("account_login"); },
    refresh: function () { return invoke("account_refresh"); },
    vehicles: function () { return invoke("account_vehicles"); },
    select: function (id) { return invoke("account_select", { id: id }); },
    logout: function () { return invoke("account_logout"); },
    sendLoginCode: function (input) { return invoke("account_send_code", { input: input }); },
    nativeLogin: function (input) { return invoke("account_native_login", { input: input }); },
    radioShown: function (place, on) { return invoke("radio_shown", { place: place, on: on }); }
  };
  Object.defineProperty(window, "nioAccount", { value: bridge, configurable: true });
  poll();
})();
