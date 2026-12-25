FROM node:26-alpine AS base
WORKDIR /app
COPY server.mjs ./

# Built only on request: docker build --target test
FROM base AS test
COPY server.test.mjs ./
RUN node --test

FROM base
CMD ["node", "server.mjs"]
