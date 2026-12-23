import { mount } from 'svelte';
import './styles/theme.css';
import './styles/base.css';
import App from './App.svelte';
import { lastTheme, showTheme } from './lib/theme';

// Before anything is drawn, so the page never flashes another color.
showTheme(lastTheme());

mount(App, { target: document.getElementById('app')! });
