import React from 'react';
import ReactDOM from 'react-dom/client';
import '@fontsource-variable/manrope/index.css';
import '@fontsource-variable/bricolage-grotesque/index.css';
import './api';
import App from './App';
import './styles.css';

const root = document.getElementById('root');
if (!root) throw new Error('Root element not found');

ReactDOM.createRoot(root).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
