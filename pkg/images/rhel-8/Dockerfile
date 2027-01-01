FROM quay.io/rockylinux/rockylinux:8

RUN sed -i -E -e 's/^(mirrorlist|metalink)=/#\1=/' -e 's/^#baseurl=/baseurl=/' /etc/yum.repos.d/[Rr]ocky*.repo
RUN dnf install curl --allowerasing -y # Fix for curl-minimal conflict
RUN dnf install -y dnf-plugins-core rocky-repos epel-release
RUN sed -i -E -e 's/^(mirrorlist|metalink)=/#\1=/' -e 's/^#baseurl=/baseurl=/' /etc/yum.repos.d/[Rr]ocky*.repo
RUN dnf config-manager --enable devel
