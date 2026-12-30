import { opening } from '../shared.mjs';
import words from '../words/pages/compare-payload.mjs';

export default {
  id: 'compare/payload', words,
  main: ({ w }) => opening(w),
};
