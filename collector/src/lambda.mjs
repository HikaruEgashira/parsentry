import { collect, maxBytes } from './core.mjs';

export function createHandler(env, loadSdk = () => import('@aws-sdk/client-s3')) {
  let client;
  async function put(key, bytes) {
    const { S3Client, PutObjectCommand } = await loadSdk();
    client ??= new S3Client(env.S3_ENDPOINT ? { endpoint: env.S3_ENDPOINT, forcePathStyle: true } : {});
    try {
      await client.send(new PutObjectCommand({
        Bucket: env.EVIDENCE_BUCKET, Key: key, Body: bytes,
        ContentType: 'application/json', IfNoneMatch: '*',
      }));
    } catch (error) {
      if (error.$metadata?.httpStatusCode !== 412) throw error;
    }
  }

  return async event => {
    const method = event.requestContext.http.method;
    const headers = new Headers(event.headers);
    let body;
    if (method === 'POST' && event.body) {
      const limit = event.isBase64Encoded ? Math.ceil(maxBytes / 3) * 4 : maxBytes;
      if (event.body.length > limit) headers.set('content-length', String(maxBytes + 1));
      else body = Buffer.from(event.body, event.isBase64Encoded ? 'base64' : 'utf8');
    }
    const path = event.rawPath === '/v1/evidence' ? event.rawPath : '/';
    const request = new Request(`https://collector.invalid${path}`, { method, headers, body });
    const response = await collect(request, { token: env.COLLECTOR_TOKEN, put });
    return { statusCode: response.status, headers: Object.fromEntries(response.headers), body: await response.text() };
  };
}

export const handler = createHandler(process.env);
