// The server settings' sections (docs/proposal-ui.md 1.12), by the keys of GET /v1/admin/settings.

export const SECTIONS: Record<string, { title: string; lead: string; keys: string[] }> = {
  network: { title: 'Network', lead: 'Where apps reach this server, and HTTPS. The listen address and TLS are read from wirephoto.toml at start.', keys: ['public_url', 'http.origins', 'http.trusted_proxies', 'listen', 'tls'] },
  people: { title: 'People', lead: 'Personal libraries and the storage a new person gets.', keys: ['users.personal_root', 'users.default_quota'] },
  previews: { title: 'Previews', lead: 'The preview cache: on disk, in memory, and whether 640 px previews are made ahead of time.', keys: ['cache.pregenerate', 'cache.max_size', 'cache.memory'] },
  decoding: { title: 'Decoding', lead: 'How previews are made: workers, the GPU, HEIC and ffmpeg.', keys: ['decode.workers', 'decode.gpu', 'decode.gpu_device', 'decode.heic', 'decode.ffmpeg'] },
  background: { title: 'Background work', lead: 'Reading files, making previews and hashing run at low priority, and wait while the API is busy.', keys: ['background.yield_seconds'] },
  logs: { title: 'Logs and audit', lead: 'Log files, the access log and how long the audit trail is kept.', keys: ['log.file', 'log.keep_days', 'log.access', 'log.audit_days'] },
  server: { title: 'Server', lead: 'Where wirephoto keeps its index and cache, and what the web UI and the admin API may do.', keys: ['data', 'ui.enabled', 'admin.enabled', 'admin.restart'] },
};
