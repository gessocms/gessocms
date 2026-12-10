import { render } from 'preact';
import { App } from './App';
import { useMockApi } from './api/client';
import { AuthGate } from './auth/AuthGate';
import './styles.css';

// The dev mock has no server, so it skips sign-in; real servers always gate.
render(
  useMockApi() ? <App /> : <AuthGate><App /></AuthGate>,
  document.getElementById('app')!,
);
