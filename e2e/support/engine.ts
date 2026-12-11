import { web } from '@e2e-dev/web';

// One engine handle shared by the config and by tests that need the live
// Playwright page (see `surfaceOf`), e.g. to attach a WebAuthn authenticator.
export const engine = web();
