window.GroupView = {
    group: null,
    tracks: [],
    members: [],

    async init() {
        const urlParams = new URLSearchParams(window.location.search);
        const id = urlParams.get('id');
        if(!id) return Router.navigate('/groups');

        try {
            this.group = await API.get(`/groups/${id}`);
            const [tracksRes, membersRes] = await Promise.all([
                API.get(`/groups/${id}/tracks`),
                API.get(`/groups/${id}/members`)
            ]);
            this.tracks = tracksRes.map(pt => pt.track);
            this.members = membersRes;
            this.render();
        } catch(e) {
            console.error(e);
            document.getElementById('main-content').innerHTML = '<p>Group not found or access denied.</p>';
        }
    },

    render() {
        document.getElementById('group-header').innerHTML = `
            <h2>${this.group.name}</h2>
            <p style="color:var(--text-secondary)">ID: ${this.group.id}</p>
        `;

        const tbody = document.getElementById('group-tracks-body');
        tbody.innerHTML = this.tracks.map((track, i) => `
            <tr>
                <td>${i + 1}</td>
                <td>
                    <div style="display:flex; align-items:center; gap:10px;">
                        <img src="${track.cover_url || '/placeholder.png'}" style="width: 40px; height: 40px;">
                        ${track.title}
                    </div>
                </td>
                <td>${track.artist_name}</td>
                <td>
                    <button class="btn btn-secondary" onclick='Player.playTrack(${JSON.stringify(track).replace(/'/g, "&apos;")})'>Play</button>
                </td>
            </tr>
        `).join('');

        const mList = document.getElementById('group-members');
        mList.innerHTML = this.members.map(m => `
            <li style="margin-bottom: 5px; color:var(--text-secondary)">
                User #${m.user_id} (${m.role})
            </li>
        `).join('');
    }
};
