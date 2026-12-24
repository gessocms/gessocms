// A small identity provider on this computer. Whoever is set as `person` is
// signed in there already, so it sends the browser straight back.
import { createHash, generateKeyPairSync, randomUUID, sign } from 'node:crypto';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';

export const CLIENT = { id: 'gesso-e2e', secret: 'e2e-client-secret' };

export type Person = { sub: string; email: string; name: string; groups?: string[] };

export type Provider = {
  issuer: string;
  person: Person | null;
  close: () => Promise<void>;
};

const encoded = (value: unknown) => Buffer.from(JSON.stringify(value)).toString('base64url');

export async function startProvider(): Promise<Provider> {
  const { privateKey, publicKey } = generateKeyPairSync('rsa', { modulusLength: 2048 });
  const asked = new Map<string, { nonce: string; challenge: string; person: Person }>();
  const provider: Provider = {
    issuer: '',
    person: null,
    close: () => new Promise((done) => {
      server.closeAllConnections();
      server.close(() => done());
    }),
  };
  const server = createServer(async (req, res) => {
    const url = new URL(req.url ?? '/', provider.issuer);
    const json = (value: unknown, status = 200) => {
      res.writeHead(status, { 'content-type': 'application/json' });
      res.end(JSON.stringify(value));
    };
    if (url.pathname === '/.well-known/openid-configuration') {
      return json({
        issuer: provider.issuer,
        authorization_endpoint: `${provider.issuer}/authorize`,
        token_endpoint: `${provider.issuer}/token`,
        jwks_uri: `${provider.issuer}/keys`,
        response_types_supported: ['code'],
        id_token_signing_alg_values_supported: ['RS256'],
        code_challenge_methods_supported: ['S256'],
      });
    }
    if (url.pathname === '/keys') {
      return json({ keys: [{ ...publicKey.export({ format: 'jwk' }), kid: 'one', use: 'sig', alg: 'RS256' }] });
    }
    if (url.pathname === '/authorize') {
      const get = (name: string) => url.searchParams.get(name) ?? '';
      const back = new URL(get('redirect_uri'));
      back.searchParams.set('state', get('state'));
      if (provider.person) {
        const code = randomUUID();
        asked.set(code, { nonce: get('nonce'), challenge: get('code_challenge'), person: provider.person });
        back.searchParams.set('code', code);
      } else {
        back.searchParams.set('error', 'access_denied');
      }
      res.writeHead(302, { location: back.href });
      return res.end();
    }
    if (url.pathname === '/token') {
      let text = '';
      for await (const part of req) text += part;
      const form = new URLSearchParams(text);
      const basic = 'Basic ' + Buffer.from(`${CLIENT.id}:${CLIENT.secret}`).toString('base64');
      const question = asked.get(form.get('code') ?? '');
      asked.delete(form.get('code') ?? '');
      const verifier = createHash('sha256').update(form.get('code_verifier') ?? '').digest('base64url');
      if (req.headers.authorization !== basic) return json({ error: 'invalid_client' }, 401);
      if (question?.challenge !== verifier) return json({ error: 'invalid_grant' }, 400);
      const now = Math.floor(Date.now() / 1000);
      const claims = {
        iss: provider.issuer, aud: CLIENT.id, iat: now, exp: now + 300,
        nonce: question.nonce, email_verified: true, ...question.person,
      };
      const signed = `${encoded({ alg: 'RS256', kid: 'one' })}.${encoded(claims)}`;
      const signature = sign('sha256', Buffer.from(signed), privateKey).toString('base64url');
      return json({ id_token: `${signed}.${signature}`, access_token: randomUUID(), token_type: 'Bearer' });
    }
    json({ error: 'not_found' }, 404);
  });
  await new Promise<void>((ready) => server.listen(0, '127.0.0.1', ready));
  provider.issuer = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  return provider;
}
