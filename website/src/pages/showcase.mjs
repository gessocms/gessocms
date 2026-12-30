import { opening } from '../shared.mjs';
import words from '../words/pages/showcase.mjs';

export default {
  id: 'showcase', words,
  main: ({ w }) => opening(w),
};
