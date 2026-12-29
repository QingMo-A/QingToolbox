import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'
export default defineConfig({plugins:[vue()],worker:{format:'es'},build:{target:'es2022'}})
