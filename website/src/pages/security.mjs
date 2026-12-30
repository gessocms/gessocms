import { opening } from '../shared.mjs';
import words from '../words/pages/security.mjs';

export default {
  id: 'security', words,
  main: ({ w }) => opening(w),
};
