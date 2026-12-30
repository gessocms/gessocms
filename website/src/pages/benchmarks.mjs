import { opening } from '../shared.mjs';
import words from '../words/pages/benchmarks.mjs';

export default {
  id: 'benchmarks', words,
  main: ({ w }) => opening(w),
};
