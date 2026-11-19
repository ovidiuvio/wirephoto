// Two apps from one page: the guest gallery at /s/<token> (small, phone first, no account) and the signed-in app.
// Each is its own chunk, so a guest never downloads the app (docs/proposal-ui.md 3.1).
import '@fontsource-variable/inter';
import './styles/tokens.css';
import { applyAccent, savedAccent } from './lib/accent';

applyAccent(savedAccent());

const target = document.getElementById('app')!;
if (location.pathname.startsWith('/s/')) void import('./guest/guest').then((m) => m.start(target));
else void import('./app').then((m) => m.start(target));
