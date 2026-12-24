import { Plugin, PluginKey, type EditorState } from 'prosemirror-state';
import { Decoration, DecorationSet, type EditorView } from 'prosemirror-view';
import { fileKind, mediaId } from './allow';
import { shownAs } from './commands';
import { t } from '../words';

/** What the media library says about a file. `name` is what the file is called there. */
export type Picture = { src: string; alt: string; name?: string; width: number | null; height: number | null };

export const isImage = (file: File) => /^image\//.test(file.type);

export type Job = { file: File; state: 'busy' | 'failed' | 'done'; error: string; picture: Picture | null };

const key = new PluginKey('uploads');

/**
 * Files on their way to the library. A figure holds the place of each one
 * and names its job, so it can be moved, given a caption, removed and restored
 * by undo while the file is still going up.
 */
export class Uploads {
  private jobs = new Map<string, Job>();
  private view: EditorView | null = null;

  constructor(
    private send: (file: File) => Promise<Picture>,
    private changed: (job: Job) => void,
  ) {}

  get(id: string | null): Job | undefined {
    return id ? this.jobs.get(id) : undefined;
  }

  /** Files still going up for figures in the document. */
  busy(state: EditorState): number {
    let n = 0;
    state.doc.descendants((node) => {
      if (this.get(node.attrs.upload)?.state === 'busy') n++;
      return !node.isTextblock;
    });
    return n;
  }

  add(file: File): string {
    const id = `u${this.jobs.size + 1}-${Math.random().toString(36).slice(2, 8)}`;
    this.jobs.set(id, { file, state: 'busy', error: '', picture: null });
    this.run(id);
    return id;
  }

  retry(id: string) {
    const job = this.jobs.get(id);
    if (job?.state !== 'failed') return;
    job.state = 'busy';
    this.run(id);
    this.report(job);
  }

  private run(id: string) {
    const job = this.jobs.get(id) as Job;
    this.send(job.file)
      .then((picture) => {
        if (!(isImage(job.file) ? mediaId : fileKind)(picture.src)) throw new Error(t('richtext.uploads.the_server_did_not_accept'));
        job.picture = picture;
        job.state = 'done';
      })
      .catch((e: unknown) => {
        job.state = 'failed';
        job.error = e instanceof Error && e.message ? e.message : t('richtext.uploads.the_upload_did_not_finish');
      })
      .finally(() => this.report(job));
  }

  private report(job: Job) {
    const { view } = this;
    if (!view || view.isDestroyed) return;
    view.dispatch(view.state.tr.setMeta(key, true).setMeta('addToHistory', false));
    this.changed(job);
  }

  plugin(): Plugin {
    return new Plugin({
      key,
      view: (view) => {
        this.view = view;
        return {};
      },
      props: {
        // How far a file is, is not in the document. The mark makes its card draw itself again.
        decorations: (state) => {
          const marks: Decoration[] = [];
          state.doc.descendants((node, pos) => {
            const job = this.get(node.attrs.upload);
            if (job) marks.push(Decoration.node(pos, pos + node.nodeSize, { class: `is-${job.state}` }));
            return !node.isTextblock;
          });
          return marks.length ? DecorationSet.create(state.doc, marks) : null;
        },
      },
      // Only attributes change, so undo still finds the figure it added.
      appendTransaction: (trs, _, state) => {
        if (!trs.some((tr) => tr.docChanged || tr.getMeta(key))) return null;
        const tr = state.tr.setMeta('addToHistory', false);
        state.doc.descendants((node, pos) => {
          const picture = this.get(node.attrs.upload)?.picture;
          if (picture) {
            // Words that were written meanwhile stay.
            for (const [name, value] of Object.entries({ ...shownAs(picture), upload: null })) {
              tr.setNodeAttribute(pos, name, (/^(alt|name)$/.test(name) && node.attrs[name]) || value);
            }
          }
          return !node.isTextblock;
        });
        return tr.docChanged ? tr : null;
      },
    });
  }
}
