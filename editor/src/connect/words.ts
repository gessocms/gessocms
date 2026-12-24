/** Every word of the screens "Connect an AI app" and "Allow an app". */
import type { Level, Reach } from './logic';

export const LEVELS: Record<Level, { name: string; detail: string }> = {
  look: { name: 'Look', detail: 'It can read about your site, drafts too. It cannot change anything.' },
  suggest: { name: 'Suggest changes', detail: 'It can also suggest changes. Nothing changes until a person keeps them.' },
  publish: {
    name: 'Suggest, and publish what people kept',
    detail: 'It can also publish changes that a person has kept. Nothing goes live that nobody looked at.',
  },
};

export const NEVER_SEES = 'It never sees messages from visitors, passwords or the people in your team.';

/** The first line depends on what an app can do here at all. */
const INTRO: Record<Level, string> = {
  look: 'Ask Claude or ChatGPT about your site. It can read, and it cannot change anything.',
  suggest: 'Ask Claude or ChatGPT to work on your site. It suggests, you decide.',
  publish: 'Ask Claude or ChatGPT to work on your site. It suggests, you decide.',
};

export const REACH: Record<Reach, { ok: boolean; title: string; detail: string }> = {
  ok: {
    ok: true,
    title: 'Your site answers at this address.',
    detail: 'If an app still cannot reach it, a firewall may let only some visitors in.',
  },
  computer: {
    ok: false,
    title: 'This address only works on this computer.',
    detail: 'Claude on the web and ChatGPT cannot reach this site directly. Easiest: Claude Code on the same computer.',
  },
  network: {
    ok: false,
    title: 'This address only works in your own network.',
    detail: 'Claude on the web and ChatGPT cannot reach this site directly. Easiest: Claude Code on a computer in the same network.',
  },
  notHttps: {
    ok: false,
    title: 'This address does not start with https.',
    detail: 'Apps on the web only connect to a secure address. Ask the person who set up this site to add a certificate.',
  },
  dns: {
    ok: false,
    title: 'The name in this address leads nowhere.',
    detail: 'Check the name with the company where you registered it. A new name can take some hours to work.',
  },
  tls: {
    ok: false,
    title: 'The certificate of this address is not accepted.',
    detail: 'It may have ended, or belong to another name. Ask the person who set up this site to renew it.',
  },
  silent: {
    ok: false,
    title: 'Nothing answered at this address.',
    detail: 'This can also mean that the server cannot call itself. Open the address on a phone without Wi-Fi to be sure.',
  },
  other: {
    ok: false,
    title: 'Something else answered at this address.',
    detail: 'Another site or a sign-in page may stand in front of this one. The setting GESSO_ORIGIN has to be the address of the editor.',
  },
};

export const APPS = [
  {
    name: 'Claude',
    steps: 'Add a custom connector and paste the address. On a company plan, an owner has to add it.',
    help: 'https://claude.com/docs/connectors/custom/add-unlisted.md',
  },
  {
    name: 'ChatGPT',
    steps: 'Turn on developer mode, make a new app and paste the address.',
    help: 'https://developers.openai.com/api/docs/guides/developer-mode.md',
  },
  {
    name: 'Claude Code',
    steps: 'Run this in a terminal. Then type /mcp in Claude Code to sign in.',
    help: 'https://code.claude.com/docs/en/mcp.md',
  },
] as const;

export const TUNNELS = [
  { name: 'Claude', help: 'https://claude.com/docs/connectors/custom/add-unlisted.md' },
  { name: 'ChatGPT', help: 'https://developers.openai.com/api/docs/guides/secure-mcp-tunnels.md' },
] as const;

export const screen = {
  title: 'Connect an AI app',
  intro: (most: Level) => INTRO[most],
  loading: 'Loading connections…',
  failed: 'Couldn’t load the connections.',
  retry: 'Try again',
  copy: 'Copy',
  copied: 'Copied',
  copyByHand: 'Select the text and copy it.',
  address: 'Copy this address',
  addressLabel: 'Address for AI apps',
  checking: 'Checking whether the address answers…',
  check: 'Check again',
  checkFailed: 'Couldn’t check the address.',
  tunnel: 'ChatGPT and Claude for companies also offer a tunnel. That is a job for a technical person.',
  paste: 'Paste it in your app',
  help: (app: string) => `How to, by the makers of ${app}`,
  command: 'Command for Claude Code',
  sentence: 'Try this sentence',
  /** Has to be something the tools can answer. */
  example: 'Which pages does my site have, and which of them can visitors see?',
  may: 'What it may do',
  mayIntro: 'You choose this when the app asks to connect. It never gets more rights than you have.',
  suggested: 'Suggested',
  tools: (names: string[]) => `Now: ${names.join(', ')}.`,
  notYours: 'Your role does not allow this.',
  connected: 'Connected',
  none: 'No app is connected yet.',
  app: 'App',
  person: 'Person',
  since: 'Connected',
  you: 'You',
  level: 'May do',
  used: 'Last used',
  neverUsed: 'Not yet',
  through: (host: string) => `Signed in through ${host}`,
  /** The second host is where the description of the app comes from. */
  described: (host: string, source: string) => `Signed in through ${host}, described by ${source}`,
  /** Tells connections with one name apart. */
  whose: (app: string, person: string, since: string, twin?: string) => `${app}, ${person}, connected ${since}${twin ? `, ${twin}` : ''}`,
  key: 'Key',
  stopped: (mine: boolean) => `Stopped: ${mine ? 'your' : 'their'} role needs two-step sign-in, and this was connected without it.${mine ? ' Connect it again.' : ''}`,
  keyEnds: (day: string) => `Key, ends ${day}`,
  keyEnded: (day: string) => `Key, ended ${day}`,
  less: (level: string) => `${level}, because the role of the person changed`,
  disconnect: 'Disconnect',
  disconnectOne: (app: string) => `Disconnect ${app}`,
  disconnectText: (app: string) => `${app} loses access at once. What it did so far stays. It can only come back when somebody connects it again.`,
  disconnected: (app: string) => `${app} is disconnected.`,
  cancel: 'Cancel',
  more: 'Show more',
  loadingMore: 'Loading…',
  hidden: 'Your team has more connections than this list shows.',
};

export const keys = {
  title: 'Apps that cannot sign in',
  intro: 'Some apps and scripts ask for a key instead. A key works like a password for this site: give it to one app only.',
  make: 'Make a key',
  name: 'Name',
  namePlaceholder: 'For example, Cursor',
  level: 'May do',
  ends: 'Ends after',
  days: { 30: '30 days', 90: '90 days', 365: 'One year' } as Record<number, string>,
  never: 'No end',
  neverHint: 'Choose this only if you will remember to disconnect it.',
  create: 'Make key',
  creating: 'Making…',
  shown: 'Your new key',
  once: 'Copy it now. It will not be shown again. The app sends it with each request, like this:',
  label: 'Header with the key',
  saved: 'I’ve saved it',
};

export const limits = {
  title: 'Limits for each connection',
  intro: 'They keep a busy app from slowing down your site. An app that reaches a limit is told to wait.',
  perMinute: 'Calls in a minute',
  perDay: 'Calls in a day',
  kilobytes: 'Largest request, in KB',
  save: 'Save limits',
  saving: 'Saving…',
  saved: 'Limits saved.',
};

export const consent = {
  checking: 'Checking the app…',
  title: (app: string, site: string) => `Connect ${app} to ${site}?`,
  /** The name is what the app calls itself; the host is proven. */
  who: (app: string) => `The app calls itself ${app}. Its description comes from`,
  back: 'After this you go back to',
  thisComputer: (host: string) => `an app on this computer (${host})`,
  local: (app: string) => `Any program on this computer can call itself ${app}. Go on only if you just started this there yourself.`,
  as: (person: string) => `It works with your account, ${person}, and never gets more rights than you have.`,
  choose: 'What it may do',
  connect: 'Connect',
  connecting: 'Connecting…',
  cancel: 'Cancel',
  leaving: 'Going back to the app. You can close this page.',
  failed: 'This app cannot be connected',
  asksBack: 'It asks you to go back to',
  goBack: (host: string) => `Go back to ${host}`,
  replace: (count: number, since: string) => count === 1 ? `Replace my connection from ${since}` : `Replace my ${count} connections with this app`,
  replaceLocal: 'Leave this off if you also use the app on another computer. It would lose access there.',
  replaceWeb: 'Turn this off if you also use the app with another account. It would lose access there.',
  full: 'You have as many connections as one person may have. Disconnect one you no longer use, then try again.',
  apps: 'Open AI apps',
  retry: 'Try again',
  editor: 'Open the editor',
  end: 'You can disconnect it at any time under AI apps.',
};
