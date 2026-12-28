import { setBlockType } from 'prosemirror-commands';
import type { Command } from 'prosemirror-state';
import type { EditorView } from 'prosemirror-view';
import type { MediaKind } from '../media/formats';
import { insertCallout, insertFold, insertRule, insertTable, setBlock, toggleList, toggleQuote } from './commands';
import { schema } from './schema';
import type { Block } from './slash';
import { t } from '../words';

const { nodes: n } = schema;

/** What the editor's own surroundings can do for a block. */
export type Asks = {
  upload: (() => void) | null;
  /** Choose a file of this kind from the library, or put one there first. */
  library: ((kind: MediaKind) => void) | null;
  /** Choose several pictures of the library, for a gallery. */
  pictures: (() => void) | null;
  embed: () => void;
  /** Ask where a button leads, and what it says. */
  button: () => void;
};

/** Everything the slash menu and the insert menu offer. */
export function blocksFor({ upload, library, pictures, embed, button }: Asks): Block[] {
  const run = (command: Command) => (view: EditorView) => void command(view.state, view.dispatch, view);
  const block = (id: string, title: string, hint: string, words: string, icon: string, action: (view: EditorView) => void): Block => ({
    id, title, hint, words, icon, run: action,
  });
  return [
    block('text', t('richtext.blocks.text'), t('richtext.blocks.plain_paragraph'), t('richtext.blocks.paragraph_normal'), 'text', run(setBlock(n.paragraph))),
    block('h2', t('richtext.blocks.heading'), t('richtext.blocks.starts_a_section'), t('richtext.blocks.title_h1_h2_large'), 'H2', run(setBlockType(n.heading, { level: 2 }))),
    block('h3', t('richtext.blocks.subheading'), t('richtext.blocks.inside_a_section'), t('richtext.blocks.heading_h3_medium'), 'H3', run(setBlockType(n.heading, { level: 3 }))),
    block('h4', t('richtext.blocks.small_heading'), t('richtext.blocks.inside_a_subsection'), 'h4', 'H4', run(setBlockType(n.heading, { level: 4 }))),
    block('bullets', t('richtext.blocks.bulleted_list'), t('richtext.blocks.in_any_order'), t('richtext.blocks.bullets_unordered_ul_points'), 'bullets', run(toggleList('bullets'))),
    block('numbers', t('richtext.blocks.numbered_list'), t('richtext.blocks.step_by_step'), t('richtext.blocks.ordered_ol_steps'), 'numbers', run(toggleList('numbers'))),
    block('tasks', t('richtext.blocks.task_list'), t('richtext.blocks.with_checkboxes'), t('richtext.blocks.todo_checklist_checkbox'), 'tasks', run(toggleList('tasks'))),
    block('quote', t('richtext.blocks.quote'), t('richtext.blocks.someone_elses_words'), t('richtext.blocks.blockquote_citation'), 'quote', run(toggleQuote())),
    ...(upload ? [block('image', t('richtext.blocks.image'), t('richtext.blocks.upload_from_this_device'), t('richtext.blocks.picture_photo_upload'), 'image', upload)] : []),
    ...(library ? [
      block('library', t('richtext.blocks.image_from_library'), t('richtext.blocks.already_uploaded'), t('richtext.blocks.media_picture_photo'), 'library', () => library('image')),
      ...(pictures ? [block('gallery', t('richtext.blocks.gallery'), t('richtext.blocks.pictures_side_by_side'), t('richtext.blocks.images_photos_grid'), 'gallery', pictures)] : []),
      block('video', t('richtext.blocks.video'), t('richtext.blocks.mp4_or_webm_with_its'), t('richtext.blocks.film_movie_clip_media'), 'video', () => library('video')),
      block('audio', t('richtext.blocks.audio'), t('richtext.blocks.a_recording_with_a_player'), t('richtext.blocks.sound_music_podcast_media'), 'audio', () => library('audio')),
      block('file', t('richtext.blocks.file'), t('richtext.blocks.a_pdf_or_another_file'), t('richtext.blocks.document_pdf_download_attachment_media'), 'file', () => library('document')),
    ] : []),
    block('callout', t('richtext.blocks.callout'), t('richtext.blocks.a_box_for_a_note'), t('richtext.blocks.note_tip_warning_box'), 'callout', run(insertCallout)),
    block('fold', t('richtext.blocks.fold'), t('richtext.blocks.opens_with_a_click'), t('richtext.blocks.toggle_details_accordion'), 'fold', run(insertFold)),
    block('button', t('richtext.blocks.button'), t('richtext.blocks.a_link_that_stands_out'), t('richtext.blocks.link_call_to_action'), 'button', button),
    block('table', t('richtext.blocks.table'), t('richtext.blocks.rows_and_columns'), 'grid', 'table', run(insertTable())),
    block('code', t('richtext.blocks.code_block'), t('richtext.blocks.keeps_every_space'), t('richtext.blocks.pre_snippet_program'), 'codeblock', run(setBlockType(n.code_block))),
    block('embed', t('richtext.blocks.embed'), t('richtext.blocks.youtube_vimeo_google_maps_calendly'), t('richtext.blocks.youtube_video_map_calendar_iframe'), 'embed', embed),
    block('divider', t('richtext.blocks.divider'), t('richtext.blocks.a_line_across'), t('richtext.blocks.horizontal_rule_hr_separator'), 'divider', run(insertRule)),
  ];
}
