# The arm64 image without emulation (release.sh image): the arm64 binary
# cross-built by linux_build.sh on hub/Dockerfile's runtime, with no RUN
# step, so nothing executes for arm64 here. Same entrypoint, user, volume
# and ports as hub/Dockerfile.
ARG RUNTIME=nonroot
FROM gcr.io/distroless/cc-debian12:${RUNTIME}
COPY camstead-hub /usr/local/bin/camstead-hub
COPY legal/ /usr/share/doc/camstead/
ENV CAMSTEAD_DATA_DIR=/data
VOLUME ["/data"]
EXPOSE 8443/tcp 8555/udp
ENTRYPOINT ["/usr/local/bin/camstead-hub"]
CMD ["run"]
