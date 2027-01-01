FROM quay.io/rockylinux/rockylinux:8

RUN sed -i -e 's/^mirrorlist=/#mirrorlist=/' -e 's/^#baseurl=/baseurl=/' /etc/yum.repos.d/[Rr]ocky*.repo
RUN dnf install curl --allowerasing -y # Fix for curl-minimal conflict
RUN dnf install -y dnf-plugins-core rocky-repos epel-release
RUN dnf config-manager --enable devel
