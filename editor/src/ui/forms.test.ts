import { describe, expect, it } from 'vitest';
import { fieldProblem, problemOf } from './fieldErrors';
import { differs } from './unsaved';

const sources = import.meta.glob<string>('../{auth,connect,media,pages,panels/ai,share}/**/*.tsx', {
  query: '?raw', import: 'default', eager: true,
});
/** Parts of other screens, which keep their input and ask. */
const PARTS = ['../auth/PasswordField.tsx', '../pages/Goal.tsx', '../pages/MenuLinks.tsx', '../pages/SiteHeader.tsx', '../pages/ThemeLook.tsx', '../pages/ownerProof.tsx'];
/** Controls whose every change is applied or saved at once, or only narrows a list, and what cannot be changed. */
const NOTHING_TO_LOSE = [
  '../auth/Account.tsx', '../auth/RecoveryKey.tsx', '../auth/SsoAccount.tsx', '../connect/Consent.tsx', '../connect/Copyable.tsx', '../connect/EndConnections.tsx',
  '../connect/LevelChoice.tsx', '../pages/Analytics.tsx', '../pages/Audit.tsx', '../pages/Backups.tsx',
  '../pages/Live.tsx', '../pages/ManyPages.tsx', '../pages/Messages.tsx', '../pages/PageList.tsx', '../pages/Preferences.tsx', '../pages/SearchFile.tsx', '../pages/Seo.tsx', '../share/Given.tsx',
];

it('has a warning for unsaved input on every screen with a form', () => {
  const forms = Object.keys(sources).filter((path) => /<(input|Input|textarea|select|Select)\b/.test(sources[path]));
  expect(forms.length).toBeGreaterThan(20);
  const silent = forms.filter((path) => !PARTS.includes(path) && !sources[path].includes('useUnsaved('));
  expect(silent.sort()).toEqual(NOTHING_TO_LOSE);
});

it('never drops an error that is about no field on screen', () => {
  const forms = Object.keys(sources).filter((path) => sources[path].includes('useFieldErrors('));
  expect(forms.length).toBeGreaterThan(15);
  expect(forms.filter((path) => !sources[path].includes('.rest()'))).toEqual([]);
});

describe('a refused form', () => {
  it('takes the field and the words from the server', () => {
    expect(problemOf({ error: 'validation', message: 'Another page already uses this address.', field: 'slug' }))
      .toEqual({ field: 'slug', message: 'Another page already uses this address.' });
    expect(problemOf(fieldProblem('title', 'Title is required.'))).toEqual({ field: 'title', message: 'Title is required.' });
  });

  it('says what to do instead of repeating a code', () => {
    expect(problemOf(new Error('invalid email'))).toEqual({
      field: 'email', message: 'Enter an email address, such as name@example.com.',
    });
    expect(problemOf(new Error('invalid provider')).message).toBe('This is not a valid provider. Check it and try again.');
    expect(problemOf(new Error('')).message).not.toBe('');
    expect(problemOf(undefined)).toEqual({ field: '', message: 'That didn’t work. Try again.' });
  });
});

it('compares a draft with what was saved', () => {
  expect(differs({ a: ['x'] }, { a: ['x'] })).toBe(false);
  expect(differs({ a: ['x'] }, { a: [] })).toBe(true);
});
