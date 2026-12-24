import { t } from '../words';

/** What went wrong, for a person. `fetch` throws a TypeError when nothing answers. */
export const messageOf = (cause: unknown) =>
  cause instanceof TypeError ? t('api.request.couldnt_reach_the_server_check') : cause instanceof Error && cause.message ? cause.message : t('api.request.the_request_failed_please_try');
