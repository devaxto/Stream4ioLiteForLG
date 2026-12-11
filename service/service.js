'use strict';
var Service = require('webos-service');
var run = require('./runner');
var torrent = require('./torrent')();
var service = new Service('org.streamlite.webos.service');
service.register('run', function (message) {
  run(message.payload, function (response) { message.respond(response); });
});
service.register('torrent', torrent.start, torrent.cancel);
