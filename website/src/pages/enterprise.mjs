import { opening } from '../shared.mjs';
import words from '../words/pages/enterprise.mjs';

export default {
  id: 'enterprise', words,
  main: ({ w }) => opening(w),
};
