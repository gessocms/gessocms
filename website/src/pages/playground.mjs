import { opening } from '../shared.mjs';
import words from '../words/pages/playground.mjs';

export default {
  id: 'playground', words,
  main: ({ w }) => opening(w),
};
