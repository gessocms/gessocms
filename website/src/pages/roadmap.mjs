import { opening } from '../shared.mjs';
import words from '../words/pages/roadmap.mjs';

export default {
  id: 'roadmap', words,
  main: ({ w }) => opening(w),
};
