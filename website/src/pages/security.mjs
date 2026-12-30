import { address, docs, next, opening, part, row, rows } from '../shared.mjs';
import words from '../words/pages/security.mjs';

/** Where the link of each row leads, in the order of the words. */
const LINKS = {
  site: ['run/hosts', 'run/internet', 'run/security/#editor-and-api-in-the-binary', 'run/security/#uploaded-files', 'run/forms'],
  people: ['run/sign-in/#passwords-and-sessions', 'run/sign-in', 'run/sign-in/#lockout', 'run/roles', 'run/approval', 'run/activity', 'run/identity-provider'],
  content: ['run/backup', 'run/backup/#get-everything-back', 'write/old-version', 'run/security/#secrets-at-rest', 'run/update', 'run/take-along'],
  out: ['run/security/#requests-to-other-servers', 'run/update/#hear-of-a-new-version', 'write/claude', 'run/addons', 'run/statistics'],
  yours: ['run/update', 'run/internet', 'run/backup/#to-another-computer-with-a-scheduler', 'run/sign-in/#ask-everybody-for-it', 'run/roles', 'run/monitor'],
};

export default {
  id: 'security', words,
  main: (d) => {
    const { site, t, w } = d;
    const to = (place) => (place.includes('#') ? `${site.docs}/${place}` : docs(site, place));
    const file = (path) => `${site.repo}/blob/main/${path}`;
    const list = (id) => rows(w[id].rows.map((one, i) => row(one, to(LINKS[id][i]))));
    const both = (id, more) => part({ id: `the-${id}`, headline: w[id].headline, lead: w[id].lead, more }, list(id));
    const report = `${site.repo}/security/advisories/new`;
    return [
      opening({ ...w, buttons: [['#report', w.toReport], [docs(site, 'run/security'), w.inDocs]] }),
      both('site'), both('people'), both('content'), both('out'),
      part({ id: 'checks', headline: w.checks.headline, lead: w.checks.lead }, rows(w.checks.rows.map((one, i) => row(one, file(['.github/workflows/ci.yml', '.github/workflows/audit.yml', '.github/workflows/codeql.yml', 'SECURITY.md', 'docs/RELEASING.md'][i]))))),
      both('yours', [address(t, 'pricing'), w.prices]),
      part({ id: 'report', dark: true, headline: w.report.headline, lead: w.report.lead, more: [report, w.report.form] }, rows(w.report.rows.map((one, i) => row(one, [, , , file('SECURITY.md'), `${site.docs}/${LINKS.out[1]}`][i])))),
      next({ headline: w.end, lead: w.endLead, buttons: [[docs(site, 'run/security'), w.inDocs], [file('SECURITY.md'), w.policy]] }),
    ].join('\n  ');
  },
};
