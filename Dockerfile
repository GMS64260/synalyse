# Image de production de Synalyse : un binaire, aucune autre dépendance que PostgreSQL.
FROM rust:1-slim-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY migrations ./migrations
COPY tracker ./tracker
COPY web ./web
COPY vendor ./vendor
RUN cargo build --release --locked

FROM debian:trixie-slim
RUN useradd --system --uid 10001 --no-create-home synalyse \
    && install -d -o synalyse -g synalyse /var/lib/synalyse
COPY --from=build /src/target/release/synalyse /usr/local/bin/synalyse
USER synalyse
ENV SYNALYSE_LISTEN=0.0.0.0:8292 SYNALYSE_DATA_DIR=/var/lib/synalyse
VOLUME /var/lib/synalyse
EXPOSE 8292
ENTRYPOINT ["synalyse"]
# Le serveur refuse de démarrer sur un schéma en retard. Appliquez d'abord les migrations avec
# la même image : `docker run --rm -e SYNALYSE_DATABASE_URL=… -e SYNALYSE_DATABASE_OWNER_URL=… <image> migrate`,
# ou, pour un seul serveur, remplacez la commande par `serve --migrate` (hors migrations lourdes).
# Le serveur a besoin des deux mêmes adresses : il crée les partitions mensuelles avec la seconde.
CMD ["serve"]
