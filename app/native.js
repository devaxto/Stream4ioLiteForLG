/* ES5 bridge. The app still works if the native service cannot run on a TV. */
(function () {
  'use strict';
  var pending = [];
  var status = 'fallback ES5';
  window.StreamLiteNative = {
    status: function () { return status; },
    torrent: function (source, cb) {
      var bridge, timer, closed = false, started = false;
      function stop() {
        if (closed) { return; }
        closed = true;
        clearTimeout(timer);
        window.removeEventListener('pagehide', stop);
        if (bridge) {
          bridge.onservicecallback = null;
          if (bridge.cancel) { try { bridge.cancel(); } catch (ignore) {} }
        }
      }
      function fail(text) {
        if (closed) { return; }
        stop();
        cb(new Error(text));
      }
      try {
        bridge = new window.PalmServiceBridge();
        window.addEventListener('pagehide', stop);
        bridge.onservicecallback = function (raw) {
          var response;
          try { response = JSON.parse(raw); } catch (err) { fail('Risposta del servizio torrent non valida.'); return; }
          if (!response.returnValue) { fail(response.errorText || 'Servizio torrent non disponibile.'); return; }
          if (response.starting || started) { return; }
          if (typeof response.url !== 'string' || !/^http:\/\/127\.0\.0\.1:\d{1,5}\/[a-f0-9]{32}$/.test(response.url)) {
            fail('Indirizzo del player non valido.'); return;
          }
          started = true;
          clearTimeout(timer);
          cb(null, response.url);
        };
        timer = setTimeout(function () { fail('Il servizio torrent non risponde.'); }, 37000);
        // Defer the call so the caller can retain the cancel function first.
        setTimeout(function () {
          if (closed) { return; }
          try {
            bridge.call('luna://org.streamlite.webos.service/torrent', JSON.stringify({
              subscribe: true, hash: source.infoHash, fileIdx: source.fileIdx,
              sources: Array.isArray(source.sources) ? source.sources.slice(0, 12) : []
            }));
          } catch (err) { fail('Servizio torrent non disponibile.'); }
        }, 0);
      } catch (err) { setTimeout(function () { fail('Servizio torrent non disponibile.'); }, 0); }
      return stop;
    },
    run: function (cmd, payload, cb) {
      if (!window.PalmServiceBridge) { cb(new Error('Native bridge unavailable')); return; }
      var bridge, timer, done = false;
      function finish(err, value) {
        if (done) { return; }
        done = true;
        if (err && err.message !== 'Native core busy') { status = 'fallback ES5'; }
        clearTimeout(timer);
        var index = pending.indexOf(bridge);
        if (index >= 0) { pending.splice(index, 1); }
        if (bridge) {
          bridge.onservicecallback = null;
          if (bridge.cancel) { try { bridge.cancel(); } catch (ignore) {} }
        }
        cb(err, value);
      }
      try {
        bridge = new window.PalmServiceBridge();
        pending.push(bridge);
        bridge.onservicecallback = function (raw) {
          var response;
          try { response = JSON.parse(raw); } catch (e) { finish(new Error('Invalid native response')); return; }
          if (!response.returnValue) { finish(new Error(response.errorText || 'Native core unavailable')); return; }
          if (status === 'fallback ES5') { status = 'Rust nativo ARM'; }
          if (cmd === 'health' && response.result) { status = 'Rust nativo ARM' + (response.result.armAsm ? ' + Assembly ARM' : ''); }
          finish(null, response.result);
        };
        timer = setTimeout(function () { finish(new Error('Native core timeout')); }, 4000);
        payload.cmd = cmd;
        bridge.call('luna://org.streamlite.webos.service/run', JSON.stringify(payload));
      } catch (e2) { finish(e2); }
    }
  };
})();
