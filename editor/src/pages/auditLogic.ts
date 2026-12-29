import { inOwnWords } from '../api/answers';
import { roleLabel } from '../auth/roles';
import { readable } from '../ui/time';
import { t } from '../words';

export interface AuditFilter {
  category: string;
  actor: string;
  text: string;
  /** Days as `YYYY-MM-DD` in local time. Both are included. */
  from: string;
  until: string;
  /** Also show suggested changes and undone edits of page drafts. */
  steps: boolean;
}

export const NO_FILTER: AuditFilter = { category: '', actor: '', text: '', from: '', until: '', steps: false };

function dayStart(day: string, plus = 0): number | undefined {
  const [year, month, date] = day.split('-').map(Number);
  if (!year || !month || !date) return undefined;
  return new Date(year, month - 1, date + plus).getTime();
}

/** The query that the log and its CSV export share. */
export function auditQuery(filter: AuditFilter, before?: number): string {
  const query = new URLSearchParams();
  if (filter.category) query.set('category', filter.category);
  if (filter.actor) query.set('actor', filter.actor);
  if (filter.text.trim()) query.set('text', filter.text.trim());
  if (!filter.steps) query.set('steps', 'false');
  const from = dayStart(filter.from);
  // The end of the range is exclusive, so it is the next day's start.
  const until = dayStart(filter.until, 1);
  if (from !== undefined) query.set('from', String(from));
  if (until !== undefined) query.set('until', String(until));
  if (before !== undefined) query.set('before', String(before));
  const text = query.toString();
  return text && '?' + text;
}

/** Every event the server records. A test in audit.rs holds the list to that. */
const NAMES: Record<string, string> = {
  login: t('pages.auditLogic.signed_in'),
  login_failed: t('pages.auditLogic.sign_in_failed'),
  password_login: t('pages.auditLogic.signed_in_with_a_password'),
  logout: t('pages.auditLogic.signed_out'),
  logout_others: t('pages.auditLogic.signed_out_other_sessions'),
  logout_everywhere: t('pages.auditLogic.signed_out_everywhere'),
  session_ended_by_owner: t('pages.auditLogic.sessions_ended_by_an_owner'),
  session_lifetime: t('pages.auditLogic.length_of_sessions_changed'),
  login_new_browser: t('pages.auditLogic.signed_in_from_a_new'),
  login_new_browser_answered: t('pages.auditLogic.new_browser_answered_for'),
  sso_login: t('pages.auditLogic.signed_in_with_the_identity'),
  sso_failed: t('pages.auditLogic.sign_in_with_the_identity'),
  sso_connected: t('pages.auditLogic.identity_provider_connected'),
  sso_disconnected: t('pages.auditLogic.identity_provider_disconnected'),
  sso_saved: t('pages.auditLogic.identity_provider_set_up'),
  sso_removed: t('pages.auditLogic.identity_provider_removed'),
  sso_required: t('pages.auditLogic.identity_provider_required'),
  sso_optional: t('pages.auditLogic.identity_provider_no_longer_required'),
  sso_let_in: t('pages.auditLogic.removed_person_let_in_again'),
  user_joined: t('pages.auditLogic.account_made_by_the_identity'),
  recovery_failed: t('pages.auditLogic.recovery_failed'),
  password_recovered: t('pages.auditLogic.password_reset'),
  reset_link_created: t('pages.auditLogic.reset_link_created'),
  reset_link_ended: t('pages.auditLogic.reset_link_ended'),
  reset_mail_asked: t('pages.auditLogic.link_to_a_new_password'),
  reset_by_mail: t('pages.auditLogic.new_passwords_by_mail_switched'),
  two_factor_on: t('pages.auditLogic.two_step_sign_in_turned'),
  two_factor_off: t('pages.auditLogic.two_step_sign_in_turned_2'),
  two_factor_codes: t('pages.auditLogic.new_recovery_codes'),
  two_factor_policy: t('pages.auditLogic.two_step_sign_in_requirement'),
  bootstrap: t('pages.auditLogic.first_owner_created'),
  change_record: t('pages.auditLogic.draft_edit_received'),
  change_keep: t('pages.auditLogic.draft_edited'),
  change_undo: t('pages.auditLogic.edit_undone'),
  'change.suggest': t('pages.auditLogic.change_suggested'),
  'change.keep': t('pages.auditLogic.change_kept'),
  'change.publish': t('pages.auditLogic.change_published'),
  'change.discard': t('pages.auditLogic.change_discarded'),
  'change.reopen': t('pages.auditLogic.change_reopened'),
  'change.undo': t('pages.auditLogic.change_taken_back'),
  'change.picture': t('pages.auditLogic.change_picture'),
  'change.expire': t('pages.auditLogic.change_expired'),
  'redirect.create': t('pages.auditLogic.redirect_added'),
  'redirect.delete': t('pages.auditLogic.redirect_removed'),
  back_to_live: t('pages.auditLogic.draft_set_back_to_what'),
  role_changed: t('pages.auditLogic.access_changed'),
  role_made: t('pages.auditLogic.role_made'),
  role_saved: t('pages.auditLogic.role_saved'),
  role_deleted: t('pages.auditLogic.role_deleted'),
  ai_team_save: t('pages.auditLogic.ai_team_save'),
  ai_team_delete: t('pages.auditLogic.ai_team_delete'),
  form_cap_reached: t('pages.auditLogic.form_is_full'),
  'appearance.follow_theme': t('pages.auditLogic.pages_set_to_follow_the'),
  'approval.bypass': t('pages.auditLogic.approval_skipped'),
  'item.update': t('pages.auditLogic.item_changed'),
  'media.update': t('pages.auditLogic.image_description_changed'),
  'page.approval.approve': t('pages.auditLogic.page_approved'),
  'page.approval.request_changes': t('pages.auditLogic.page_changes_requested'),
  'page.approval.submit': t('pages.auditLogic.page_sent_for_review'),
  'page.approval.withdraw': t('pages.auditLogic.page_review_withdrawn'),
  'page.schedule': t('pages.auditLogic.page_scheduled'),
  'page.schedule.failed': t('pages.auditLogic.scheduled_publish_failed'),
  'page.schedule.stale': t('pages.auditLogic.scheduled_publish_stopped'),
  'page.seo': t('pages.auditLogic.search_settings_changed'),
  'page.trash': t('pages.auditLogic.page_moved_to_trash'),
  'page.unpublish': t('pages.auditLogic.page_taken_offline'),
  'page.update': t('pages.auditLogic.page_renamed_or_moved'),
  'comment.delete': t('pages.auditLogic.comment_of_a_guest_deleted'),
  'preview_address.set': t('pages.auditLogic.address_for_previews_on_the'),
  'preview_link.create': t('pages.auditLogic.preview_link_made'),
  'preview_link.delete': t('pages.auditLogic.preview_link_withdrawn'),
  'review.approve': t('pages.auditLogic.change_approved'),
  'review.decline': t('pages.auditLogic.change_declined'),
  'review.submit': t('pages.auditLogic.change_sent_for_review'),
  'site.rename': t('pages.auditLogic.site_renamed'),
  'page.home': t('pages.auditLogic.home_page_changed'),
  'page.put_back': t('pages.auditLogic.page_put_back_to_the'),
  'site.metrics': t('pages.auditLogic.page_view_counting_changed'),
  'support.open': t('pages.auditLogic.door_opened_for_support'),
  'support.enter': t('pages.auditLogic.support_came_in'),
  'support.look': t('pages.auditLogic.support_looked_at'),
  'support.end': t('pages.auditLogic.support_visit_ended'),
  'site.moved': t('pages.auditLogic.site_moved_here'),
  'site.restored': t('pages.auditLogic.backup_restored'),
  'site.switch': t('pages.auditLogic.site_switched'),
  'audit.keep': t('pages.auditLogic.time_the_log_is_kept'),
  'updates.check': t('pages.auditLogic.look_for_new_versions'),
  'site.policy': t('pages.auditLogic.approval_rule_changed'),
  'site.facts': t('pages.auditLogic.details_put_in'),
  'site.facts.undo': t('pages.auditLogic.details_taken_out'),
  'site.settings': t('pages.auditLogic.site_address_language_or_time'),
  'webhook.redeliver': t('pages.auditLogic.webhook_sent_again'),
  'webhook.test': t('pages.auditLogic.webhook_test_sent'),
  ai_prompt: t('pages.auditLogic.ai_asked'),
  'api_key.create': t('pages.auditLogic.api_key_made'),
  'api_key.end': t('pages.auditLogic.api_key_deleted'),
  'connection.create': t('pages.auditLogic.ai_app_or_key_connected'),
  'connection.replace': t('pages.auditLogic.ai_app_replaced'),
  'connection.end': t('pages.auditLogic.ai_app_or_key_disconnected'),
  'connection.end_reuse': t('pages.auditLogic.ai_app_disconnected_its_token'),
  'connection.limits': t('pages.auditLogic.limits_for_ai_apps_changed'),
  setup: t('pages.auditLogic.ev_setup'),
  session_revoked: t('pages.auditLogic.ev_session_revoked'),
  passkey_added: t('pages.auditLogic.ev_passkey_added'),
  passkey_removed: t('pages.auditLogic.ev_passkey_removed'),
  passkey_renamed: t('pages.auditLogic.ev_passkey_renamed'),
  password_set: t('pages.auditLogic.ev_password_set'),
  password_disabled: t('pages.auditLogic.ev_password_disabled'),
  profile_author: t('pages.auditLogic.ev_profile_author'),
  profile_updated: t('pages.auditLogic.ev_profile_updated'),
  invite_created: t('pages.auditLogic.ev_invite_created'),
  invite_redeemed: t('pages.auditLogic.ev_invite_redeemed'),
  invite_revoked: t('pages.auditLogic.ev_invite_revoked'),
  user_removed: t('pages.auditLogic.ev_user_removed'),
  version_save: t('pages.auditLogic.ev_version_save'),
  version_delete: t('pages.auditLogic.ev_version_delete'),
  version_restore: t('pages.auditLogic.ev_version_restore'),
  ai_key_save: t('pages.auditLogic.ev_ai_key_save'),
  ai_key_delete: t('pages.auditLogic.ev_ai_key_delete'),
  'page.create': t('pages.auditLogic.ev_page_create'),
  'page.publish': t('pages.auditLogic.ev_page_publish'),
  'page.restore': t('pages.auditLogic.ev_page_restore'),
  'page.delete': t('pages.auditLogic.ev_page_delete'),
  'page.schedule.cancel': t('pages.auditLogic.ev_page_schedule_cancel'),
  'item.create': t('pages.auditLogic.ev_item_create'),
  'item.duplicate': t('pages.auditLogic.ev_item_duplicate'),
  'item.publish': t('pages.auditLogic.ev_item_publish'),
  'item.unpublish': t('pages.auditLogic.ev_item_unpublish'),
  'item.trash': t('pages.auditLogic.ev_item_trash'),
  'item.restore': t('pages.auditLogic.ev_item_restore'),
  'item.delete': t('pages.auditLogic.ev_item_delete'),
  'item.order': t('pages.auditLogic.ev_item_order'),
  'item.export': t('pages.auditLogic.ev_item_export'),
  'item.put_back': t('pages.auditLogic.ev_item_put_back'),
  'item.schedule': t('pages.auditLogic.ev_item_schedule'),
  'item.schedule.cancel': t('pages.auditLogic.ev_item_schedule_cancel'),
  'item.approval.approve': t('pages.auditLogic.ev_item_approval_approve'),
  'item.approval.request_changes': t('pages.auditLogic.ev_item_approval_request_changes'),
  'item.approval.submit': t('pages.auditLogic.ev_item_approval_submit'),
  'item.approval.withdraw': t('pages.auditLogic.ev_item_approval_withdraw'),
  'part.create': t('pages.auditLogic.ev_part_create'),
  'template.create': t('pages.auditLogic.ev_template_create'),
  'template.save': t('pages.auditLogic.ev_template_save'),
  'template.delete': t('pages.auditLogic.ev_template_delete'),
  'template.export': t('pages.auditLogic.ev_template_export'),
  'template.import': t('pages.auditLogic.ev_template_import'),
  'collection.create': t('pages.auditLogic.ev_collection_create'),
  'collection.update': t('pages.auditLogic.ev_collection_update'),
  'collection.delete': t('pages.auditLogic.ev_collection_delete'),
  'collection.order': t('pages.auditLogic.ev_collection_order'),
  'field.create': t('pages.auditLogic.ev_field_create'),
  'field.update': t('pages.auditLogic.ev_field_update'),
  'field.delete': t('pages.auditLogic.ev_field_delete'),
  'field.deleting': t('pages.auditLogic.ev_field_deleting'),
  'field.order': t('pages.auditLogic.ev_field_order'),
  'view.create': t('pages.auditLogic.ev_view_create'),
  'view.update': t('pages.auditLogic.ev_view_update'),
  'view.delete': t('pages.auditLogic.ev_view_delete'),
  'media.upload': t('pages.auditLogic.ev_media_upload'),
  'media.replace': t('pages.auditLogic.ev_media_replace'),
  'media.delete': t('pages.auditLogic.ev_media_delete'),
  'site.import': t('pages.auditLogic.ev_site_import'),
  'site.export': t('pages.auditLogic.ev_site_export'),
  'content.export': t('pages.auditLogic.ev_content_export'),
  'site.mail': t('pages.auditLogic.ev_site_mail'),
  'import.files': t('pages.auditLogic.ev_import_files'),
  'import.start': t('pages.auditLogic.ev_import_start'),
  'import.finish': t('pages.auditLogic.ev_import_finish'),
  'import.publish': t('pages.auditLogic.ev_import_publish'),
  'import.resume': t('pages.auditLogic.ev_import_resume'),
  'import.cancel': t('pages.auditLogic.ev_import_cancel'),
  'import.undo': t('pages.auditLogic.ev_import_undo'),
  'import.delete': t('pages.auditLogic.ev_import_delete'),
  'deploy.configure': t('pages.auditLogic.ev_deploy_configure'),
  'deploy.delete': t('pages.auditLogic.ev_deploy_delete'),
  'deploy.run': t('pages.auditLogic.ev_deploy_run'),
  'deploy.success': t('pages.auditLogic.ev_deploy_success'),
  'deploy.failed': t('pages.auditLogic.ev_deploy_failed'),
  'addon.install': t('pages.auditLogic.ev_addon_install'),
  'addon.update': t('pages.auditLogic.ev_addon_update'),
  'addon.version': t('pages.auditLogic.ev_addon_version'),
  'addon.remove': t('pages.auditLogic.ev_addon_remove'),
  'addon.program': t('pages.auditLogic.ev_addon_program'),
  'addon.load': t('pages.auditLogic.ev_addon_load'),
  'addon.newest': t('pages.auditLogic.ev_addon_newest'),
  'extension.install': t('pages.auditLogic.ev_extension_install'),
  'extension.uninstall': t('pages.auditLogic.ev_extension_uninstall'),
  'extension.enable': t('pages.auditLogic.ev_extension_enable'),
  'extension.disable': t('pages.auditLogic.ev_extension_disable'),
  'extension.config': t('pages.auditLogic.ev_extension_config'),
  'webhook.create': t('pages.auditLogic.ev_webhook_create'),
  'webhook.update': t('pages.auditLogic.ev_webhook_update'),
  'webhook.delete': t('pages.auditLogic.ev_webhook_delete'),
  'form.create': t('pages.auditLogic.ev_form_create'),
  'form.settings': t('pages.auditLogic.ev_form_settings'),
  'form.open': t('pages.auditLogic.ev_form_open'),
  'form.close': t('pages.auditLogic.ev_form_close'),
  'form.delete': t('pages.auditLogic.ev_form_delete'),
  'form.export': t('pages.auditLogic.ev_form_export'),
  'form.submissions.delete': t('pages.auditLogic.ev_form_submissions_delete'),
  'form.submissions.expire': t('pages.auditLogic.ev_form_submissions_expire'),
  'backup.create': t('pages.auditLogic.ev_backup_create'),
  'backup.nightly': t('pages.auditLogic.ev_backup_nightly'),
  'backup.delete': t('pages.auditLogic.ev_backup_delete'),
  'backup.download': t('pages.auditLogic.ev_backup_download'),
  'audit.export': t('pages.auditLogic.ev_audit_export'),
  'appearance.update': t('pages.auditLogic.ev_appearance_update'),
  'page.end.plan': t('pages.auditLogic.chose_the_day_a_page'),
  'page.end.cancel': t('pages.auditLogic.took_back_the_day_a'),
  'item.end.plan': t('pages.auditLogic.chose_the_day_an_entry'),
  'item.end.cancel': t('pages.auditLogic.took_back_the_day_an'),
  'release.create': t('pages.auditLogic.release_created'),
  'release.rename': t('pages.auditLogic.release_renamed'),
  'release.delete': t('pages.auditLogic.release_deleted'),
  'release.add': t('pages.auditLogic.put_into_a_release'),
  'release.take_out': t('pages.auditLogic.taken_out_of_a_release'),
  'release.submit': t('pages.auditLogic.release_sent_for_review'),
  'release.approve': t('pages.auditLogic.release_approved'),
  'release.request_changes': t('pages.auditLogic.changes_asked_for_in_a'),
  'release.plan': t('pages.auditLogic.release_planned'),
  'release.plan.cancel': t('pages.auditLogic.took_back_the_day_of'),
  'release.publish': t('pages.auditLogic.release_published'),
  'release.failed': t('pages.auditLogic.release_could_not_go_online'),
  'release.put_back': t('pages.auditLogic.release_put_back'),
  'code.update': t('pages.auditLogic.changed_what_comes_in_from'),
  'installation.add': t('pages.auditLogic.added_another_site_to_the'),
  'installation.change': t('pages.auditLogic.changed_another_site_on_the'),
  'installation.remove': t('pages.auditLogic.removed_another_site_from_the'),
  'installation.sign_in_on': t('pages.auditLogic.one_sign_in_for_another'),
  'installation.sign_in_off': t('pages.auditLogic.one_sign_in_for_another_2'),
  'installation.open': t('pages.auditLogic.signed_in_at_another_site'),
  'promotion.create': t('pages.auditLogic.taken_over_from_another_installation'),
  'promotion.undo': t('pages.auditLogic.took_back_what_came_from'),
  'review.withdraw': t('pages.auditLogic.ev_review_withdraw'),
  'location.change': t('pages.auditLogic.ev_location_change'),
  'location.change.save': t('pages.auditLogic.ev_location_change_save'),
  'location.change.back': t('pages.auditLogic.ev_location_change_back'),
  'location.trial': t('pages.auditLogic.ev_location_trial'),
  'location.trial.end': t('pages.auditLogic.ev_location_trial_end'),
  'location.setup': t('pages.auditLogic.ev_location_setup'),
  'location.rules': t('pages.auditLogic.ev_location_rules'),
  'location.offers': t('pages.auditLogic.ev_location_offers'),
  'location.where': t('pages.auditLogic.ev_location_where'),
  'location.ask': t('pages.auditLogic.ev_location_ask'),
  'location.approve': t('pages.auditLogic.ev_location_approve'),
  'location.decline': t('pages.auditLogic.ev_location_decline'),
  'brand.agreed': t('pages.auditLogic.ev_brand_agreed'),
  'brand.asked': t('pages.auditLogic.ev_brand_asked'),
  'brand.changed': t('pages.auditLogic.ev_brand_changed'),
  'brand.home_joined': t('pages.auditLogic.ev_brand_home_joined'),
  'brand.home_left': t('pages.auditLogic.ev_brand_home_left'),
  'brand.invited': t('pages.auditLogic.ev_brand_invited'),
  'brand.joined': t('pages.auditLogic.ev_brand_joined'),
  'brand.left': t('pages.auditLogic.ev_brand_left'),
  'brand.locations': t('pages.auditLogic.ev_brand_locations'),
  'brand.opened': t('pages.auditLogic.ev_brand_opened'),
  'brand.refused': t('pages.auditLogic.ev_brand_refused'),
  'brand.removed': t('pages.auditLogic.ev_brand_removed'),
  'brand.sent': t('pages.auditLogic.ev_brand_sent'),
  'brand.shared': t('pages.auditLogic.ev_brand_shared'),
  'brand.switched': t('pages.auditLogic.ev_brand_switched'),
  'brand.taken_back': t('pages.auditLogic.ev_brand_taken_back'),
  'brand.taken_over': t('pages.auditLogic.ev_brand_taken_over'),
  'brand.used': t('pages.auditLogic.ev_brand_used'),
  'brand.values': t('pages.auditLogic.ev_brand_values'),
  'brand.widened': t('pages.auditLogic.ev_brand_widened'),
};

/** One whole sentence for each, because the words around it change in many languages. */
export const eventName = (event: string): string => NAMES[event] ?? upper(event.replace(/[._]/g, ' '));

/** Names that the server gives to its records. They tell a reader nothing. */
const ID = /^(?:[0-9A-HJKMNP-TV-Z]{26}|[0-9a-f]{64}|[0-9a-f-]{36})$/;
/** Their detail is a name or an address that somebody wrote. */
const NAMED = /^(version_(save|delete)|view\.|template\.|api_key\.|field\.(create|delete)|preview_link\.create|release\.|location\.(change|ask|approve|decline)|brand\.|import\.|media\.replace)/;
const ISO = /\b\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z/g;
/** What the server says in a detail without a name of the site in it. */
const WORDS: Record<string, string> = {
  none: t('pages.auditLogic.w_none'),
  yes: t('pages.auditLogic.w_yes'),
  no: t('pages.auditLogic.w_no'),
  on: t('pages.auditLogic.w_on'),
  off: t('pages.auditLogic.w_off'),
  enabled: t('pages.auditLogic.w_turned_on'),
  disabled: t('pages.auditLogic.w_turned_off'),
  draft: t('pages.auditLogic.w_draft'),
  published: t('pages.auditLogic.w_published'),
  scheduled: t('pages.auditLogic.w_scheduled'),
  import: t('pages.auditLogic.w_import'),
  settings: t('pages.auditLogic.w_settings'),
  options: t('pages.auditLogic.w_options'),
  events: t('pages.auditLogic.w_events'),
  secret: t('pages.auditLogic.w_secret'),
  'approval required': t('pages.auditLogic.w_approval_required'),
  'approval not required': t('pages.auditLogic.w_approval_not_required'),
  'one-time key': t('pages.auditLogic.w_one_time_key'),
  'password removed': t('pages.auditLogic.w_password_removed'),
  'two-step sign-in removed': t('pages.auditLogic.w_two_step_sign_in_removed'),
  'removes two-step sign-in': t('pages.auditLogic.w_removes_two_step_sign_in'),
  'command line': t('pages.auditLogic.w_command_line'),
  'owner can now sign in without the identity provider': t('pages.auditLogic.w_owner_can_now_sign_in_without_the_identi'),
  'it was them': t('pages.auditLogic.w_it_was_them'),
  'not them': t('pages.auditLogic.w_not_them'),
  'signed out': t('pages.auditLogic.w_signed_out'),
  'suggested change': t('pages.auditLogic.w_suggested_change'),
  'AI suggestion': t('pages.auditLogic.w_ai_suggestion'),
  discarded: t('pages.auditLogic.w_discarded'),
  'taken back': t('pages.auditLogic.w_taken_back'),
  'by group': t('pages.auditLogic.w_by_group'),
  name: t('pages.auditLogic.w_name'),
  'singular name': t('pages.auditLogic.w_singular_name'),
  description: t('pages.auditLogic.w_description'),
  template: t('pages.auditLogic.w_template'),
  'title field': t('pages.auditLogic.w_title_field'),
  key: t('pages.auditLogic.w_key'),
  type: t('pages.auditLogic.w_type'),
  required: t('pages.auditLogic.w_required'),
  position: t('pages.auditLogic.w_position'),
  help: t('pages.auditLogic.w_help'),
  language: t('pages.auditLogic.w_language'),
  'time zone': t('pages.auditLogic.w_time_zone'),
  'public address': t('pages.auditLogic.w_public_address'),
  'search file': t('pages.auditLogic.w_list_of_pages_for_search_engines'),
  title: t('pages.auditLogic.w_title'),
  address: t('pages.auditLogic.w_address'),
  slug: t('pages.auditLogic.w_address'),
  unused: t('pages.auditLogic.w_unused'),
  'at most': t('pages.auditLogic.w_at_most'),
  role: t('pages.auditLogic.w_role'),
  roles: t('pages.auditLogic.w_roles'),
  'may change the design': t('pages.auditLogic.w_may_change_the_design'),
  state: t('pages.auditLogic.w_state'),
  format: t('pages.auditLogic.w_format'),
  components: t('pages.auditLogic.w_shared_parts'),
  around: t('pages.auditLogic.w_shared_parts_on_every_page'),
  links: t('pages.auditLogic.w_menu'),
  theme: t('pages.auditLogic.w_colors_and_fonts'),
  design: t('pages.auditLogic.w_styles'),
  look: t('pages.auditLogic.w_look'),
  header: t('pages.auditLogic.w_header'),
  footer: t('pages.auditLogic.w_footer'),
  favicon: t('pages.auditLogic.w_small_picture_in_the_browser_tab'),
  head_html: t('pages.auditLogic.w_code_for_the_head_of_every_page'),
  webfont_url: t('pages.auditLogic.w_web_font'),
  webfont_family: t('pages.auditLogic.w_web_font'),
  webfont: t('pages.auditLogic.w_web_font'),
  analytics: t('pages.auditLogic.w_statistics'),
  allowedOrigins: t('pages.auditLogic.w_allowed_websites'),
  maxSubmissions: t('pages.auditLogic.w_highest_number_of_messages'),
  turnstileSiteKey: t('pages.auditLogic.w_turnstile'),
  turnstileSecret: t('pages.auditLogic.w_turnstile'),
  notifyEmail: t('pages.auditLogic.w_recipient'),
  notifyFrom: t('pages.auditLogic.w_sender'),
  from: t('pages.auditLogic.w_sender'),
  resendApiKey: t('pages.auditLogic.w_resend_key'),
  smtpHost: t('pages.auditLogic.w_mail_server'),
  smtpPort: t('pages.auditLogic.w_mail_server'),
  smtpUsername: t('pages.auditLogic.w_mail_account'),
  smtpPassword: t('pages.auditLogic.w_mail_password'),
  retentionDays: t('pages.auditLogic.w_days_that_messages_are_kept'),
  // Where somebody from support looked.
  metrics: t('pages.auditLogic.w_statistics'),
  collections: t('pages.auditLogic.w_content_types'),
  media: t('pages.auditLogic.w_media'),
  pages: t('pages.auditLogic.w_pages'),
  forms: t('pages.auditLogic.w_forms'),
  changes: t('pages.auditLogic.w_suggestions'),
  'page-templates': t('pages.auditLogic.w_templates'),
};
const COUNTED: Record<string, (count: number) => string> = {
  block: (count) => t('pages.auditLogic.n_block', { count }),
  field: (count) => t('pages.auditLogic.n_field', { count }),
  page: (count) => t('pages.auditLogic.n_page', { count }),
  place: (count) => t('pages.auditLogic.n_place', { count }),
  item: (count) => t('pages.auditLogic.n_item', { count }),
  response: (count) => t('pages.auditLogic.n_response', { count }),
  collection: (count) => t('pages.auditLogic.n_collection', { count }),
  file: (count) => t('pages.auditLogic.n_file', { count }),
  warning: (count) => t('pages.auditLogic.n_warning', { count }),
  row: (count) => t('pages.auditLogic.n_row', { count }),
  conversation: (count) => t('pages.auditLogic.n_conversation', { count }),
  moved: (count) => t('pages.auditLogic.n_moved', { count }),
};

const word = (text: string) => (Object.hasOwn(WORDS, text) ? WORDS[text]! : roleLabel(text) !== text ? roleLabel(text) : undefined);
/** `role from "editor" to "owner"`, `12 items` or a word of the list above. What somebody wrote stays as it is. */
function piece(text: string): string {
  const own = word(text);
  if (own) return own;
  const [, what, from, to] = /^([a-z ]+?) from (none|".*?") to (none|".*")$/s.exec(text) ?? [];
  if (what) {
    const value = (said: string) => (said === 'none' ? word(said)! : `"${(CODES.has(what) && word(said.slice(1, -1))) || said.slice(1, -1)}"`);
    return t('pages.auditLogic.from_to', { what: word(what) ?? what, from: value(from!), to: value(to!) });
  }
  const [, all, count, thing] = /^(all |in )?(\d+) (\w+?)s?(?: deleted)?$/.exec(text) ?? [];
  const said = thing && COUNTED[thing]?.(Number(count));
  return said ? (all === 'all ' ? t('pages.auditLogic.all_of', { what: said }) : said) : inOwnWords(text);
}
/** Settings that hold a word of this list, and not one that somebody chose. */
const CODES = new Set(['role', 'state', 'required', t('pages.auditLogic.w_may_change_the_design')]);
const pieces = (text: string) => (text.split('; ').map((part) => (part.includes('"') ? piece(part) : part.split(', ').map(piece).join(', '))).join('; '));

const upper = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/** What the change was made to; empty when only the record's own id is known. */
export function subjectName(entry: { label: string | null; subject: string | null }): string {
  return entry.label ?? (entry.subject && !ID.test(entry.subject) ? entry.subject : '');
}

export interface AuditDetail {
  event: string;
  detail: string | null;
  /** One row can stand for the many saves of somebody at work. */
  edits?: number;
  since?: number | null;
}

const LEVEL: Record<string, string> = { look: t('connect.words.look'), suggest: t('connect.words.suggest_changes'), publish: t('connect.words.suggest_and_publish_what_people') };
/** `Menu helper (key), suggest`: the app and what it may do. */
const connected = (text: string): string =>
  text.replace(/^(.*?)( \(key\))?, (look|suggest|publish)$/s, (_, name: string, key: string | undefined, level: string) => `${key ? t('pages.auditLogic.key_named', { name }) : name}, ${LEVEL[level]}`);
/** `by Menu helper`, or where a suggestion wants something: `/pricing, whole site and 3 more`. */
function suggested(text: string): string {
  const said = text.replace(/^[0-9A-HJKMNP-TV-Z]{26}: /, '');
  const [, app] = /^by (.+)$/s.exec(said) ?? [];
  if (app) return t('pages.auditLogic.by_app', { app });
  const [, some, rest] = /^(.*?)(?: and (\d+) more)?$/s.exec(said)!;
  const all = some!.split(', ').map((one) => (one === 'whole site' ? t('pages.auditLogic.whole_site') : one));
  return [...all, ...(rest ? [t('api.answers.more', { count: rest })] : [])].join(', ');
}

/** The detail as a reader needs it. The export has every row as it was recorded. */
export function detailText({ event, detail, edits = 1, since }: AuditDetail): string {
  const text = detail?.trim() ?? '';
  // What strangers try is not somebody at work.
  if (edits > 1 && since && event.endsWith('_failed')) return t('pages.auditLogic.times_since', { text: upper(pieces(text)), edits, since: readable(since) });
  if (edits > 1 && since && event === 'support.look') return `${text && upper(pieces(text)) + ', '}${t('pages.auditLogic.times', { edits, since: readable(since) })}`;
  if (edits > 1 && since) return t('pages.auditLogic.saves_since', { edits, since: readable(since) });
  if (!text || ID.test(text)) return '';
  const both = /\bfrom (none|").* to (none|")/s.test(text);
  if (both) return upper(pieces(text));
  if (event === 'page.update') {
    return t('pages.auditLogic.changed', { fields: pieces(text) });
  }
  // Rows from before both values were recorded name only the old one.
  if (event === 'site.settings' || event === 'site.rename') return t('pages.auditLogic.before', { text });
  if (event.startsWith('review.')) return eventName(text);
  if (event === 'approval.bypass') {
    return text.replace(/^([a-z]+\.[a-z._]+): /, (_, action: string) => eventName(action) + ': ');
  }
  const file = /^image\/(\w+)\S* (\d+)B \d+ variants$/.exec(text);
  if (file) return `${file[1]!.toUpperCase()}, ${Math.max(1, Math.round(Number(file[2]) / 1024))} KB`;
  // A role or a state on its own reads like a code in lower case.
  if (/^[a-z]+$/.test(text) && event.startsWith('ai_')) return upper(text).replace(/ai$/, 'AI');
  if (event.startsWith('change.')) return suggested(text);
  // `suggestion by Menu helper (ch_1), discarded`: the id is for the export.
  const [, app, became] = /^suggestion by (.+) \(\w+\)(?:, (discarded|taken back))?$/s.exec(text) ?? [];
  if (app) return upper([t('pages.auditLogic.suggestion_by', { app }), became && word(became)].filter(Boolean).join(', '));
  if (event === 'connection.create') return connected(text);
  // Names that somebody gave are nobody's to translate.
  if (NAMED.test(event)) return text;
  if (event === 'field.deleting') return text.replace(/[^,]+$/, (count) => ' ' + piece(count.trim()));
  const said = pieces(text);
  return (/^[a-z\d]/.test(text) && said !== text ? upper(said) : /^[a-z]+$/.test(text) ? upper(text) : said).replace(ISO, (at) => readable(Date.parse(at)));
}
