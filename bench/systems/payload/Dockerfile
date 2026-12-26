# The migration is written during the build, as it needs no database for that,
# and runs before the server starts.
FROM node:24.24.0-bookworm-slim@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci
COPY . .
ENV NODE_ENV=production NEXT_TELEMETRY_DISABLED=1
ARG PAYLOAD_SECRET=only-for-the-build
ARG DATABASE_URL=postgres://nobody@127.0.0.1/nothing
ENV PAYLOAD_SECRET=$PAYLOAD_SECRET DATABASE_URL=$DATABASE_URL PAYLOAD_CONFIG_PATH=src/payload.config.ts
RUN npx --no-install payload generate:importmap && npx --no-install payload migrate:create first && npm run build && chown -R node:node .next
USER node
CMD ["sh", "-c", "npx --no-install payload migrate && exec node node_modules/next/dist/bin/next start --port 3000"]
