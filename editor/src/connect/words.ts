/** Every word of the screens "AI apps" and "Allow an app". */
import { inOwnWords } from '../api/answers';
import type { Level, Reach } from './logic';
import { t } from '../words';

export const LEVELS: Record<Level, { name: string; detail: string }> = {
  look: { name: t('connect.words.look'), detail: t('connect.words.it_can_read_your_site') },
  suggest: { name: t('connect.words.suggest_changes'), detail: t('connect.words.it_can_also_suggest_changes') },
  publish: {
    name: t('connect.words.suggest_and_publish_what_people'),
    detail: t('connect.words.it_can_also_publish_changes'),
  },
};

export const NEVER_SEES = t('connect.words.it_never_sees_messages_from');

/** The first line depends on what an app can do here at all. */
const INTRO: Record<Level, string> = {
  look: t('connect.words.ask_claude_or_chatgpt_about'),
  suggest: t('connect.words.ask_claude_or_chatgpt_to'),
  publish: t('connect.words.ask_claude_or_chatgpt_to'),
};

export const REACH: Record<Reach, { ok: boolean; title: string; detail: string }> = {
  ok: {
    ok: true,
    title: t('connect.words.your_site_answers_at_this'),
    detail: t('connect.words.if_an_app_still_cannot'),
  },
  computer: {
    ok: false,
    title: t('connect.words.this_address_only_works_on'),
    detail: t('connect.words.claude_on_the_web_and'),
  },
  network: {
    ok: false,
    title: t('connect.words.this_address_only_works_in'),
    detail: t('connect.words.claude_on_the_web_and_2'),
  },
  notHttps: {
    ok: false,
    title: t('connect.words.this_address_does_not_start'),
    detail: t('connect.words.apps_on_the_web_only'),
  },
  dns: {
    ok: false,
    title: t('connect.words.the_name_in_this_address'),
    detail: t('connect.words.check_the_name_with_the'),
  },
  tls: {
    ok: false,
    title: t('connect.words.the_certificate_of_this_address'),
    detail: t('connect.words.it_may_have_ended_or'),
  },
  silent: {
    ok: false,
    title: t('connect.words.nothing_answered_at_this_address'),
    detail: t('connect.words.this_can_also_mean_that'),
  },
  other: {
    ok: false,
    title: t('connect.words.something_else_answered_at_this'),
    detail: t('connect.words.another_site_or_a_sign'),
  },
};

export const APPS = [
  {
    name: t('connect.words.claude'),
    steps: t('connect.words.add_a_custom_connector_and'),
    help: 'https://claude.com/docs/connectors/custom/add-unlisted.md',
  },
  {
    name: 'ChatGPT',
    steps: t('connect.words.turn_on_developer_mode_make'),
    help: 'https://developers.openai.com/api/docs/guides/developer-mode.md',
  },
  {
    name: t('connect.words.claude_code'),
    steps: t('connect.words.run_this_in_a_terminal'),
    help: 'https://code.claude.com/docs/en/mcp.md',
  },
] as const;

export const TUNNELS = [
  { name: t('connect.words.claude'), help: 'https://claude.com/docs/connectors/custom/add-unlisted.md' },
  { name: 'ChatGPT', help: 'https://developers.openai.com/api/docs/guides/secure-mcp-tunnels.md' },
] as const;

export const screen = {
  intro: (most: Level) => INTRO[most],
  loading: t('connect.words.loading_connections'),
  failed: t('connect.words.couldnt_load_the_connections'),
  copy: t('connect.words.copy'),
  copied: t('connect.words.copied'),
  copyByHand: t('connect.words.select_the_text_and_copy'),
  address: t('connect.words.copy_this_address'),
  addressLabel: t('connect.words.address_for_ai_apps'),
  checking: t('connect.words.checking_whether_the_address_answers'),
  check: t('connect.words.check_again'),
  checkFailed: t('connect.words.couldnt_check_the_address'),
  tunnel: t('connect.words.chatgpt_and_claude_for_companies'),
  paste: t('connect.words.paste_it_in_your_app'),
  help: (app: string) => t('connect.words.how_to_by_the_makers', { app }),
  command: t('connect.words.command_for_claude_code'),
  sentence: t('connect.words.try_this_sentence'),
  /** Has to be something the tools can answer. */
  example: t('connect.words.which_pages_have_pictures_without'),
  may: t('connect.words.what_it_may_do'),
  mayIntro: t('connect.words.you_choose_this_when_the'),
  recommended: t('connect.words.recommended'),
  tools: (names: string[]) => t('connect.words.now', { names: names.map(inOwnWords).join(', ') }),
  notYours: t('connect.words.your_role_does_not_allow'),
  connected: t('connect.words.connected'),
  none: t('connect.words.no_app_is_connected_yet'),
  app: t('connect.words.app'),
  person: t('connect.words.person'),
  since: t('connect.words.connected'),
  you: t('connect.words.you'),
  level: t('connect.words.may_do'),
  used: t('connect.words.last_used'),
  neverUsed: t('connect.words.not_yet'),
  through: (host: string) => t('connect.words.signed_in_through', { host }),
  /** The second host is where the description of the app comes from. */
  described: (host: string, source: string) => t('connect.words.signed_in_through_described_by', { host, source }),
  /** Tells connections with one name apart. */
  whose: (app: string, person: string, since: string, twin?: string) => t('connect.words.connected_2', { app, person, since, value: twin ? `, ${twin}` : '' }),
  key: t('connect.words.key'),
  stopped: (mine: boolean) => t('connect.words.stopped_role_needs_two_step', { value: mine ? t('connect.words.your') : t('connect.words.their'), value2: mine ? t('connect.words.connect_it_again') : '' }),
  keyEnds: (day: string) => t('connect.words.key_ends', { day }),
  keyEnded: (day: string) => t('connect.words.key_ended', { day }),
  less: (level: string) => t('connect.words.because_the_role_of_the', { level }),
  disconnect: t('connect.words.disconnect'),
  disconnectOne: (app: string) => t('connect.words.disconnect_2', { app }),
  disconnectText: (app: string) => t('connect.words.loses_access_at_once_what', { app }),
  disconnected: (app: string) => t('connect.words.is_disconnected', { app }),
  cancel: t('connect.words.cancel'),
  more: t('connect.words.show_more'),
  loadingMore: t('connect.words.loading'),
  hidden: t('connect.words.your_team_has_more_connections'),
};

export const keys = {
  title: t('connect.words.apps_that_cannot_sign_in'),
  intro: t('connect.words.some_apps_and_scripts_ask'),
  make: t('connect.words.make_a_key'),
  name: t('connect.words.name'),
  namePlaceholder: t('connect.words.for_example_cursor'),
  level: t('connect.words.may_do'),
  ends: t('connect.words.ends_after'),
  days: { 30: t('connect.words.30_days'), 90: t('connect.words.90_days'), 365: t('connect.words.one_year') } as Record<number, string>,
  never: t('connect.words.no_end'),
  neverHint: t('connect.words.choose_this_only_if_you'),
  create: t('connect.words.make_key'),
  creating: t('connect.words.making'),
  shown: t('connect.words.your_new_key'),
  once: t('connect.words.copy_it_now_it_will'),
  label: t('connect.words.header_with_the_key'),
  saved: t('connect.words.ive_saved_it'),
};

export const limits = {
  title: t('connect.words.limits_for_each_connection'),
  intro: t('connect.words.they_keep_a_busy_app'),
  perMinute: t('connect.words.calls_in_a_minute'),
  perDay: t('connect.words.calls_in_a_day'),
  edits: t('connect.words.edits_in_one_call'),
  kilobytes: t('connect.words.largest_request_in_kb'),
  save: t('connect.words.save_limits'),
  saving: t('connect.words.saving'),
  saved: t('connect.words.limits_saved'),
};

export const consent = {
  checking: t('connect.words.checking_the_app'),
  title: (app: string, site: string) => t('connect.words.connect_to', { app, site }),
  /** The name is what the app calls itself; the host is proven. */
  who: (app: string) => t('connect.words.the_app_calls_itself_its', { app }),
  back: t('connect.words.after_this_you_go_back'),
  thisComputer: (host: string) => t('connect.words.an_app_on_this_computer', { host }),
  local: (app: string) => t('connect.words.any_program_on_this_computer', { app }),
  as: (person: string) => t('connect.words.it_works_with_your_account', { person }),
  choose: t('connect.words.what_it_may_do'),
  connect: t('connect.words.connect'),
  connecting: t('connect.words.connecting'),
  cancel: t('connect.words.cancel'),
  leaving: t('connect.words.going_back_to_the_app'),
  failed: t('connect.words.this_app_cannot_be_connected'),
  asksBack: t('connect.words.it_asks_you_to_go'),
  goBack: (host: string) => t('connect.words.go_back_to', { host }),
  replace: (count: number, since: string) => count === 1 ? t('connect.words.replace_my_connection_from', { since }) : t('connect.words.replace_my_connections_with_this', { count }),
  replaceLocal: t('connect.words.leave_this_off_if_you'),
  replaceWeb: t('connect.words.turn_this_off_if_you'),
  full: t('connect.words.you_have_as_many_connections'),
  apps: t('connect.words.open_ai_apps'),
  retry: t('connect.words.try_again'),
  editor: t('connect.words.open_the_editor'),
  end: t('connect.words.you_can_disconnect_it_at'),
};
