import type { E2EConfig } from 'e2e';
import { engine } from './support/engine.ts';

// Browser tests for the editor and the published site.
// The runner builds and starts the gesso binary on a throwaway database.
// No model is configured yet: the first tests use exact locators only.
// Agent steps (agent.act) come later, with recordings committed in .e2e/cache/
// so CI can replay them with --strict-cache and no model call.
export default {
  // All local browsers share one server, owner and IP budget.
  workers: 2,
  targets: [
    {
      name: 'web',
      engine,
      app: {
        // Keep tests isolated from any developer instance with a real database.
        url: process.env.APP_URL ?? 'http://localhost:4898',
        readyUrl: 'http://127.0.0.1:4898/healthz',
        command: {
          // Allocate once at server startup. Cancelled requests can drop the
          // only SQLite connection and wipe an in-memory test database.
          executable: 'sh',
          args: [
            '-ec',
            'mkdir -p e2e/.e2e && data=$(mktemp -d "${TMPDIR:-/tmp}/gesso-browser.XXXXXXXX") && printf %s "$data" > e2e/.e2e/data-dir && exec cargo "$@" --data-dir "$data"',
            'gesso-test',
            'run',
            '-p',
            'gesso-server',
            '--locked',
            '--',
            '--addr', '127.0.0.1:4898',
            '--origin', 'http://localhost:4898',
            '--secret',
            'e2e-ai-secret-01',
            '--ai-test-base-url',
            'http://127.0.0.1:48741',
            // Two workers with two people each come from one address.
            '--rate-limit-burst', '400',
            // support/provider.ts, for sign-in with an identity provider.
            '--allow-local-sso',
          ],
          cwd: '..',
          inheritEnv: ['CARGO_*', 'RUSTUP_*'],
          reuseExisting: false,
          log: '.e2e/logs/app.log',
          startupTimeout: 180_000,
        },
      },
    },
  ],
} satisfies E2EConfig;
