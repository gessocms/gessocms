import { opening } from '../shared.mjs';
import words from '../words/pages/pricing.mjs';

export default {
  id: 'pricing', words,
  main: ({ w }) => opening(w),
};
