window.ProfileView = {
    async init() {
        if(!Auth.currentUser) {
            document.getElementById('main-content').innerHTML = '<p>Please log in.</p>';
            return;
        }

        const user = Auth.currentUser;
        
        document.getElementById('profile-info').innerHTML = `
            <img src="${user.avatar_url || '/placeholder.png'}" style="width: 100px; height: 100px; border-radius: 50%; object-fit: cover;">
            <div>
                <h3>${user.username}</h3>
                <p style="color:var(--text-secondary)">${user.email}</p>
                ${user.is_publisher ? '<span style="background:var(--accent-color); color:white; padding: 2px 6px; border-radius: 4px; font-size:12px;">Publisher</span>' : ''}
            </div>
        `;

        document.getElementById('prof-avatar').value = user.avatar_url || '';
        document.getElementById('prof-bio').value = user.bio || '';
        document.getElementById('prof-public').checked = user.is_public;
    },

    async save(form) {
        try {
            const data = {
                avatar_url: form.avatar_url.value || null,
                bio: form.bio.value || null,
                is_public: form.is_public.checked
            };
            const updated = await API.put('/users/me', data);
            Auth.currentUser = updated;
            alert("Profile updated!");
            this.init();
        } catch(e) {
            alert(e.message);
        }
    }
};
