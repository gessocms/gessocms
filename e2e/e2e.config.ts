import type { E2EConfig } from 'e2e';
import { engine } from './support/engine.ts';

// Browser tests for the editor and the published site.
// The runner builds and starts the gesso binary on a throwaway database.
// No model is configured yet: the first tests use exact locators only.
// Agent steps (agent.act) come later, with recordings committed in .e2e/cache/
// so CI can replay them with --strict-cache and no model call.
export default {
  targets: [
    {
      name: 'web',
      engine,
      app: {
        // `localhost`, not 127.0.0.1: passkeys are bound to the server's default
        // origin and RP ID (http://localhost:4848), which browsers insist match.
        url: process.env.APP_URL ?? 'http://localhost:4848',
        readyUrl: 'http://127.0.0.1:4848/healthz',
        command: {
          executable: 'cargo',
          args: [
            'run',
            '-p',
            'gesso-server',
            '--locked',
            '--',
            '--database-url',
            'sqlite::memory:',
            '--secret',
            'e2e-ai-secret-01',
            '--ai-test-base-url',
            'http://127.0.0.1:48741',
          ],
          cwd: '..',
          inheritEnv: ['CARGO_*', 'RUSTUP_*'],
          reuseExisting: true,
          log: '.e2e/logs/app.log',
          startupTimeout: 180_000,
        },
      },
    },
  ],
} satisfies E2EConfig;
