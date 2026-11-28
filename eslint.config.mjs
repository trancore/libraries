import js from '@eslint/js';
import { defineConfig, globalIgnores } from 'eslint/config';
import {
  createTypeScriptImportResolver,
  defaultExtensions,
} from 'eslint-import-resolver-typescript';
import { importX } from 'eslint-plugin-import-x';
import globals from 'globals';
import tseslint from 'typescript-eslint';

export default defineConfig([
  globalIgnores([
    '.vite/',
    'dist/',
    'out/',
    'src-tauri/target/',
    'src-tauri/gen/',
  ]),
  {
    files: ['**/*.{js,cjs,mjs,ts,tsx}'],
    extends: [js.configs.recommended, importX.flatConfigs.recommended],
    languageOptions: {
      globals: { ...globals.browser, ...globals.node },
    },
    settings: {
      'import-x/resolver-next': [
        createTypeScriptImportResolver({
          extensions: [...defaultExtensions, '.vue'],
        }),
      ],
    },
  },
  {
    files: ['**/*.{ts,tsx}'],
    extends: [tseslint.configs.recommended, importX.flatConfigs.typescript],
  },
]);
