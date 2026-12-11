/* One on-demand torrent worker, owned by a Luna subscription. */
'use strict';
var spawn = require('child_process').spawn;
var crypto = require('crypto');
var fs = require('fs');
var path = require('path');

function removeCache(directory) {
  var entry;
  try { entry = fs.lstatSync(directory); }
  catch (err) { if (err.code === 'ENOENT') { return; } throw err; }
  if (!entry.isDirectory()) { fs.unlinkSync(directory); return; }
  fs.readdirSync(directory).forEach(function (name) { removeCache(path.join(directory, name)); });
  fs.rmdirSync(directory);
}

module.exports = function createTorrent(binary, directory) {
  var active = null;
  binary = binary || path.join(__dirname, 'streamlite-torrent');
  directory = directory || path.join(__dirname, '.streamlite-torrent-cache');

  function stop(job) {
    if (job.stopping) { return; }
    job.stopping = true;
    clearTimeout(job.timer);
    job.child.stdin.end();
    job.killTimer = setTimeout(function () { job.child.kill('SIGKILL'); }, 2500);
  }

  return {
    start: function (message) {
      function fail(text) { message.respond({returnValue: false, errorText: text}); }
      if (!message.isSubscription) { fail('La riproduzione richiede una sottoscrizione Luna.'); return; }
      if (active) { fail('È già in corso una riproduzione torrent.'); return; }
      var payload = message.payload || {};
      var index = payload.fileIdx === null ? undefined : payload.fileIdx;
      if (typeof payload.hash !== 'string' || !/^[0-9a-f]{40}$/i.test(payload.hash) ||
          (index !== undefined && (typeof index !== 'number' ||
            index < 0 || index > 2147483647 || index % 1 !== 0))) {
        fail('Sorgente torrent non valida.'); return;
      }

      var trackers = [];
      (Array.isArray(payload.sources) ? payload.sources.slice(0, 12) : []).forEach(function (source) {
        if (typeof source !== 'string' || source.length > 1024 ||
            Buffer.byteLength(JSON.stringify(source), 'utf8') > 1024) { return; }
        var tracker = /^(?:tracker:)?((?:udp|https?):\/\/\S+)$/i.exec(source);
        if (tracker) { trackers.push(tracker[1]); }
      });

      var token, child;
      try {
        removeCache(directory);
        token = crypto.randomBytes(16).toString('hex');
        child = spawn(binary, [directory], {stdio: ['pipe', 'pipe', 'ignore']});
      } catch (err) { fail('Impossibile avviare il motore torrent sulla TV.'); return; }
      var job = {child: child, owner: message.uniqueToken, ready: false, stopping: false, buffer: ''};
      active = job;

      function finishError(errorText) {
        if (job.stopping) { return; }
        stop(job);
        fail(errorText);
      }

      child.stdin.on('error', function () { finishError('Motore torrent non disponibile.'); });
      child.on('error', function () { finishError('Motore ARM non avviabile su questa TV.'); });
      child.on('close', function () {
        clearTimeout(job.killTimer);
        clearTimeout(job.timer);
        try { removeCache(directory); } catch (err) {}
        active = null;
        if (!job.stopping) { fail('Il motore torrent si è arrestato.'); }
      });

      child.stdout.setEncoding('utf8');
      child.stdout.on('data', function (chunk) {
        if (job.stopping) { return; }
        job.buffer += chunk;
        if (job.buffer.length > 4096) { finishError('Risposta del motore non valida.'); return; }
        var end = job.buffer.indexOf('\n');
        while (end >= 0 && !job.stopping) {
          parseLine(job.buffer.slice(0, end));
          job.buffer = job.buffer.slice(end + 1);
          end = job.buffer.indexOf('\n');
        }
      });

      function parseLine(line) {
        var data;
        try { data = JSON.parse(line); }
        catch (err) { finishError('Risposta del motore non valida.'); return; }
        if (data && typeof data.error === 'string') { finishError(data.error); return; }
        var stream = data && typeof data.url === 'string' && /^http:\/\/127\.0\.0\.1:(\d{1,5})\/([a-f0-9]{32})$/.exec(data.url);
        if (!stream || stream[2] !== token || +stream[1] < 1 || +stream[1] > 65535 || job.ready) {
          finishError('Indirizzo del player non valido.'); return;
        }
        job.ready = true;
        clearTimeout(job.timer);
        message.respond({returnValue: true, url: data.url});
      }

      job.timer = setTimeout(function () { finishError('Avvio del torrent scaduto.'); }, 35000);
      child.stdin.write(JSON.stringify({hash: payload.hash, fileIdx: index, trackers: trackers, token: token}) + '\n');
      message.respond({returnValue: true, starting: true});
    },

    cancel: function (message) {
      if (active && active.owner === message.uniqueToken) { stop(active); }
    }
  };
};
