import { t } from '../words';

/** Languages to choose from for a code block. Any other name is kept as it is. */
export const LANGUAGES: [string, string][] = [
  ['', t('richtext.languages.plain_text')], ['bash', t('richtext.languages.bash')], ['c', 'C'], ['cpp', 'C++'], ['csharp', 'C#'], ['css', 'CSS'], ['diff', t('richtext.languages.diff')],
  ['go', t('richtext.languages.go')], ['graphql', 'GraphQL'], ['html', 'HTML'], ['java', t('richtext.languages.java')], ['javascript', 'JavaScript'], ['json', 'JSON'],
  ['kotlin', t('richtext.languages.kotlin')], ['markdown', t('richtext.languages.markdown')], ['php', 'PHP'], ['python', t('richtext.languages.python')], ['ruby', t('richtext.languages.ruby')], ['rust', t('richtext.languages.rust')],
  ['sql', 'SQL'], ['swift', t('richtext.languages.swift')], ['toml', 'TOML'], ['typescript', 'TypeScript'], ['xml', 'XML'], ['yaml', 'YAML'],
];

const SHORT: Record<string, string> = {
  js: 'javascript', jsx: 'javascript', mjs: 'javascript', node: 'javascript', ts: 'typescript', tsx: 'typescript', py: 'python', rb: 'ruby',
  rs: 'rust', sh: 'bash', shell: 'bash', zsh: 'bash', console: 'bash', shellscript: 'bash', yml: 'yaml', md: 'markdown', cs: 'csharp', 'c#': 'csharp',
  'c++': 'cpp', golang: 'go', kt: 'kotlin', htm: 'html', svg: 'xml', patch: 'diff', plaintext: '', text: '', txt: '', none: '',
};

/** One name for a language that people write in several ways. */
export function fullLanguage(name: string): string {
  const key = name.trim().toLowerCase();
  return SHORT[key] ?? key;
}
