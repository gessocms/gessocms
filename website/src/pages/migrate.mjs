import { opening } from '../shared.mjs';
import words from '../words/pages/migrate.mjs';

export default {
  id: 'migrate', words,
  main: ({ w }) => opening(w),
};
