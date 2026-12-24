import { t } from '../words';

/**
 * What went wrong, for a person. `fetch` throws a TypeError when nothing answers. Other errors with a name of
 * their own come from the browser too, such as a SyntaxError for an answer that is no JSON: their words are not ours.
 */
export const messageOf = (cause: unknown) =>
  cause instanceof TypeError ? t('api.request.couldnt_reach_the_server_check')
    : cause instanceof Error && cause.name === 'Error' && cause.message ? cause.message : t('api.request.the_request_failed_please_try');
