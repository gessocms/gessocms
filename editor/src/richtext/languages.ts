/** Languages to choose from for a code block. Any other name is kept as it is. */
export const LANGUAGES: [string, string][] = [
  ['', 'Plain text'], ['bash', 'Bash'], ['c', 'C'], ['cpp', 'C++'], ['csharp', 'C#'], ['css', 'CSS'], ['diff', 'Diff'],
  ['go', 'Go'], ['graphql', 'GraphQL'], ['html', 'HTML'], ['java', 'Java'], ['javascript', 'JavaScript'], ['json', 'JSON'],
  ['kotlin', 'Kotlin'], ['markdown', 'Markdown'], ['php', 'PHP'], ['python', 'Python'], ['ruby', 'Ruby'], ['rust', 'Rust'],
  ['sql', 'SQL'], ['swift', 'Swift'], ['toml', 'TOML'], ['typescript', 'TypeScript'], ['xml', 'XML'], ['yaml', 'YAML'],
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
