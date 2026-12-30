import { opening } from '../shared.mjs';
import words from '../words/pages/agencies.mjs';

export default {
  id: 'agencies', words,
  main: ({ w }) => opening(w),
};
