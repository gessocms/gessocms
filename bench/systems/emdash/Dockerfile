FROM node:24.24.0-bookworm-slim@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202
WORKDIR /app
RUN mkdir data && chown node:node data
COPY package.json package-lock.json ./
RUN npm ci
COPY . .
ENV NODE_ENV=production ASTRO_TELEMETRY_DISABLED=1 HOST=0.0.0.0 PORT=4321
RUN npm run build
USER node
CMD ["sh", "start.sh"]
