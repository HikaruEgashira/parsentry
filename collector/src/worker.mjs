import { collect } from './core.mjs';

export default {
  fetch(request, env) {
    return collect(request, {
      token: env.COLLECTOR_TOKEN,
      put: (key, bytes) => env.EVIDENCE_BUCKET.put(key, bytes, {
        onlyIf: { etagDoesNotMatch: '*' },
        httpMetadata: { contentType: 'application/json' },
      }),
    });
  },
};
