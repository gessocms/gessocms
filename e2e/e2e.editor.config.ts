import type { E2EConfig } from 'e2e';
import { web } from '@e2e-dev/web';

// Editor-only config: runs the Vite dev server in mock mode, no backend needed.
export default {
  // Separate folder so the default config (server on :4848) does not pick these up.
  tests: ["editor-tests/**/*.e2e.ts"],
  targets: [
    {
      name: 'editor',
      engine: web(),
      app: {
        url: 'http://127.0.0.1:5173',
        command: {
          executable: 'npm',
          args: ['run', 'dev', '--', '--host', '127.0.0.1', '--port', '5173'],
          cwd: '../editor',
          reuseExisting: true,
          log: '.e2e/logs/editor.log',
        },
      },
    },
  ],
} satisfies E2EConfig;
