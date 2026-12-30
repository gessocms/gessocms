import { opening } from '../shared.mjs';
import words from '../words/pages/changelog.mjs';

export default {
  id: 'changelog', words,
  main: ({ w }) => opening(w),
};
