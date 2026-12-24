FROM node:24.24.0-bookworm-slim@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202
WORKDIR /app
RUN mkdir data && chown node:node data
COPY package.json package-lock.json ./
RUN npm ci
COPY . .
ENV NODE_ENV=production ASTRO_TELEMETRY_DISABLED=1 HOST=0.0.0.0 PORT=4321
RUN npm run build
USER node
# Fills the database on the first start. Later starts leave it as it is.
CMD ["sh", "-c", "[ -e data/filled ] || { npx --no-install emdash seed /content/emdash/seed.json --database ./data/data.db && touch data/filled; }; exec node ./dist/server/entry.mjs"]
