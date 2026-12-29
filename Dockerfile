FROM node:22-slim AS builder
WORKDIR /app

RUN apt-get update && apt-get install -y --no-install-recommends python3 make g++ && rm -rf /var/lib/apt/lists/*

COPY package*.json ./
RUN npm ci

COPY tsconfig.json tsconfig.build.json ./
COPY src ./src
RUN npm run build && npm prune --omit=dev

FROM node:22-slim AS runner
WORKDIR /app
ENV NODE_ENV=production

RUN apt-get update && apt-get install -y --no-install-recommends fonts-dejavu-core libjemalloc2 && rm -rf /var/lib/apt/lists/* && JEMALLOC_PATH="$(find /usr/lib -name 'libjemalloc.so.2' | head -n1)" && test -n "$JEMALLOC_PATH" && ln -sf "$JEMALLOC_PATH" /usr/local/lib/libjemalloc.so.2

ENV LD_PRELOAD=/usr/local/lib/libjemalloc.so.2
ENV MALLOC_ARENA_MAX=2
ENV NODE_OPTIONS="--max-old-space-size=128 --optimize-for-size"

COPY --from=builder /app/package*.json ./
COPY --from=builder /app/node_modules ./node_modules
COPY --from=builder /app/dist ./dist
COPY migrations ./migrations

CMD ["node", "dist/index.js"]
